//! Native audio backend for the in-app preview player.
//!
//! Playback lives on a dedicated thread that owns a rodio [`Sink`] (rodio's
//! `OutputStream` is `!Send`, so it can't sit in Tauri's shared state). The UI
//! talks to it through [`Player`]: commands go over an mpsc channel, and a
//! shared [`PlayerStatus`] snapshot is polled back for the seek bar / time.
//!
//! Gapless is the whole point (#30): the sink is kept primed with the current
//! track *and* the next one, so rodio streams from one into the other with no
//! decode gap at the boundary. The frontend feeds the "next" track whenever the
//! current one changes (see the status `wants_next` flag), which also realizes
//! auto-advance (#29) natively — the sink simply plays through the queue.
//!
//! Every format we handle decodes through rodio/Symphonia, including OGG, which
//! the previous WebView `<audio>` player couldn't play.
//!
//! The same decoder also feeds tempo detection in [`tempo`] (#536).
//!
//! The thread outlives a missing output device: it keeps taking commands, says
//! so in the status, and retries the device on the next play.

mod aiff;
mod decode;
mod mp4;
pub mod tempo;

#[cfg(feature = "playback")]
include!("device.rs");
