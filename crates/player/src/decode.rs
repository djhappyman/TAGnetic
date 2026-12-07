use crate::{aiff, mp4};
use rodio::Decoder;
use std::fs::File;
use std::io::{BufReader, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

/// Through [`aiff::AudioFile`], which reads every file as it is except an AIFF
/// with padding before its samples, which Symphonia would refuse (#525). The
/// length goes to the decoder as `TryFrom<File>` would pass it: without it
/// Symphonia calls a FLAC unseekable (#190).
///
/// Symphonia panics on some damaged headers instead of returning an error: an
/// AIFF that states a sample rate of 0 fails an assert, an MP3 it reads as
/// having no channels divides by zero (#721). The player thread opens every
/// queued track here, so one such file stopped the player until a restart. As
/// an error, the file is just one that cannot be played. The same goes for a
/// panic while it decodes, which [`PanicSafe`] turns into the end of the track.
///
/// An MP4 whose sample tables state more entries than the file holds is
/// refused before the decoder sees it: the decoder would reserve room for all
/// of them first, and an allocation that large can abort the app (#727).
pub(crate) fn open_decoder(
    path: &Path,
) -> Result<PanicSafe<Decoder<BufReader<aiff::AudioFile>>>, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    decode_file(file)
}

pub(crate) fn decode_file(
    file: File,
) -> Result<PanicSafe<Decoder<BufReader<aiff::AudioFile>>>, String> {
    let len = file.metadata().map_err(|error| error.to_string())?.len();
    let mut file = BufReader::new(file);
    mp4::check(&mut file, len)?;
    file.seek(SeekFrom::Start(0))
        .map_err(|error| error.to_string())?;
    let file =
        aiff::AudioFile::from_reader(file.into_inner(), len).map_err(|error| error.to_string())?;
    let len = file.len();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Decoder::builder()
            .with_data(BufReader::new(file))
            .with_byte_len(len)
            .with_seekable(true)
            .build()
    }))
    .map_err(|_| "the file is damaged: the decoder failed on it".to_string())?
    .map(PanicSafe::new)
    .map_err(|err| err.to_string())
}

/// A source whose panics end it instead of unwinding out (#725).
///
/// Symphonia also panics part-way through some damaged files, not only on
/// their headers: a broken AAC frame indexes past one of its tables. Playback
/// pulls samples on the audio output thread, where nothing of ours could catch
/// that, so one such file could take the app down mid-track; tempo detection
/// only lost its result. A panic now ends the track at
/// that point, as if the file stopped there.
pub(crate) struct PanicSafe<S> {
    inner: S,
    /// Set once the inner source has panicked; it is not touched again.
    pub(crate) failed: bool,
}

impl<S> PanicSafe<S> {
    pub(crate) fn new(inner: S) -> Self {
        Self {
            inner,
            failed: false,
        }
    }
}

impl<S: rodio::Source> Iterator for PanicSafe<S> {
    type Item = rodio::Sample;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.inner.next())).unwrap_or_else(
            |_| {
                self.failed = true;
                None
            },
        )
    }
}

impl<S: rodio::Source> rodio::Source for PanicSafe<S> {
    fn current_span_len(&self) -> Option<usize> {
        if self.failed {
            Some(0)
        } else {
            self.inner.current_span_len()
        }
    }

    fn channels(&self) -> rodio::ChannelCount {
        self.inner.channels()
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        if self.failed {
            return Err(rodio::source::SeekError::Other(std::sync::Arc::new(
                std::io::Error::other("the file is damaged: the decoder failed on it"),
            )));
        }
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.inner.try_seek(pos)))
            .unwrap_or_else(|_| {
                self.failed = true;
                Err(rodio::source::SeekError::Other(std::sync::Arc::new(
                    std::io::Error::other("the file is damaged: the decoder failed on it"),
                )))
            })
    }
}
