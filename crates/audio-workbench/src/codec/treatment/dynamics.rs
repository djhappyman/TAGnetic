//! Causal, channel-linked compression and gentle downward expansion.

use super::{db_gain, frame_peak, AudioTreatment, Biquad};

struct Envelope {
    attack: f64,
    release: f64,
    level: f64,
}

impl Envelope {
    fn new(rate: f64, attack_ms: f32, release_ms: u16) -> Self {
        let coefficient = |ms: f64| 1.0 - (-1000.0 / (rate * ms)).exp();
        Self {
            attack: coefficient(f64::from(attack_ms)),
            release: coefficient(f64::from(release_ms)),
            level: 0.0,
        }
    }

    fn advance(&mut self, peak: f64) {
        let speed = if peak > self.level {
            self.attack
        } else {
            self.release
        };
        self.level += (peak - self.level) * speed;
        if self.level < 1e-24 {
            self.level = 0.0;
        }
    }
}

struct Knee {
    gain_begins: f64,
    gain_settles: f64,
    half_width: f64,
    curve: f64,
}

struct Compressor {
    detector: Envelope,
    input_gain: f64,
    threshold: f64,
    strength: f64,
    knee: Option<Knee>,
    sidechain: Vec<Biquad>,
    gain_floor: f64,
    mix: f64,
    makeup: f64,
    reduction: f64,
}

impl Compressor {
    fn curve_gain(&self) -> f64 {
        let level = self.detector.level;
        if let Some(knee) = &self.knee {
            if level <= knee.gain_begins {
                return 1.0;
            }
            if level < knee.gain_settles {
                let position = 20.0 * (level / self.threshold).log10() + knee.half_width;
                return db_gain(knee.curve * position * position);
            }
        }
        if level <= self.threshold {
            return 1.0;
        }
        let attenuation = self.threshold / level;
        if self.strength == 0.5 {
            attenuation.sqrt()
        } else {
            attenuation.powf(self.strength)
        }
    }

    fn advance(&mut self, frame: &[f64], peak: f64) -> f64 {
        let detector_peak = if self.sidechain.is_empty() {
            peak
        } else {
            frame
                .iter()
                .zip(&mut self.sidechain)
                .fold(0.0_f64, |peak, (sample, filter)| {
                    peak.max(filter.filter(*sample).abs())
                })
        };
        self.detector.advance(detector_peak * self.input_gain);
        self.reduction = self.curve_gain().max(self.gain_floor);
        (1.0 - self.mix) + self.mix * self.reduction * self.makeup
    }
}

struct Gate {
    detector: Envelope,
    threshold: f64,
    floor: f64,
}

impl Gate {
    fn gain(&self) -> f64 {
        (self.detector.level / self.threshold).clamp(self.floor, 1.0)
    }
}

pub(super) struct Dynamics {
    compressor: Option<Compressor>,
    gate: Option<Gate>,
}

impl Dynamics {
    pub(super) fn new(settings: &AudioTreatment, rate: f64, channels: usize) -> Option<Self> {
        const DEFAULT_ATTACK: f32 = 8.0;
        const DEFAULT_RELEASE: u16 = 160;
        settings.has_dynamics().then(|| Self {
            compressor: settings.compressor_active().then(|| {
                let ratio = f64::from(if settings.compressor_ratio == 0.0 {
                    2.0
                } else {
                    settings.compressor_ratio
                });
                let threshold = db_gain(f64::from(settings.compressor_db));
                let strength = 1.0 - 1.0 / ratio;
                let attack = match settings.compressor_attack_ms {
                    0.0 => DEFAULT_ATTACK,
                    value => value,
                };
                let release = match settings.compressor_release_ms {
                    0 => DEFAULT_RELEASE,
                    value => value,
                };
                let knee = (settings.compressor_knee_db != 0).then(|| {
                    let width = f64::from(settings.compressor_knee_db);
                    Knee {
                        gain_begins: threshold * db_gain(-width / 2.0),
                        gain_settles: threshold * db_gain(width / 2.0),
                        half_width: width / 2.0,
                        curve: -strength / (2.0 * width),
                    }
                });
                Compressor {
                    detector: Envelope::new(rate, attack, release),
                    input_gain: db_gain(f64::from(settings.compressor_input_db)),
                    threshold,
                    strength,
                    knee,
                    sidechain: if settings.compressor_sidechain_hz == 0 {
                        Vec::new()
                    } else {
                        (0..channels)
                            .map(|_| {
                                Biquad::high_pass(
                                    rate,
                                    settings.compressor_sidechain_hz.min((rate * 0.45) as u16),
                                )
                            })
                            .collect()
                    },
                    gain_floor: if settings.compressor_range_db == 0 {
                        0.0
                    } else {
                        db_gain(-f64::from(settings.compressor_range_db))
                    },
                    mix: f64::from(settings.compressor_mix.unwrap_or(100)) / 100.0,
                    makeup: db_gain(f64::from(settings.compressor_makeup_db)),
                    reduction: 1.0,
                }
            }),
            gate: (settings.gate_db != 0).then(|| {
                let reduction = if settings.gate_reduction_db == 0 {
                    12
                } else {
                    settings.gate_reduction_db
                };
                Gate {
                    // Gate timing is independent of the compressor controls.
                    detector: Envelope::new(rate, DEFAULT_ATTACK, DEFAULT_RELEASE),
                    threshold: db_gain(f64::from(settings.gate_db)),
                    floor: db_gain(-f64::from(reduction)),
                }
            }),
        })
    }

    fn advance(&mut self, frame: &[f64]) -> (f64, f64) {
        let peak = frame_peak(frame);
        let compressor = self
            .compressor
            .as_mut()
            .map_or(1.0, |compressor| compressor.advance(frame, peak));
        let gate = self.gate.as_mut().map_or(1.0, |gate| {
            gate.detector.advance(peak);
            gate.gain()
        });
        (compressor, gate)
    }

    pub(super) fn gain(&mut self, frame: &[f64]) -> f64 {
        let (compressor, gate) = self.advance(frame);
        compressor * gate
    }

    /// Gain of the signal removed by the compressor, with the same gate.
    pub(super) fn difference_gain(&mut self, frame: &[f64]) -> f64 {
        let (compressor, gate) = self.advance(frame);
        (1.0 - compressor) * gate
    }

    pub(super) fn listen_detector(&mut self, frame: &mut [f64]) {
        if let Some(compressor) = &mut self.compressor {
            for (sample, filter) in frame.iter_mut().zip(&mut compressor.sidechain) {
                *sample = filter.filter(*sample);
            }
        }
    }

    pub(super) fn carry_detectors(&mut self, previous: &Self) {
        if let (Some(next), Some(previous)) = (&mut self.compressor, &previous.compressor) {
            let same_filter = next.sidechain.len() == previous.sidechain.len()
                && next
                    .sidechain
                    .iter_mut()
                    .zip(&previous.sidechain)
                    .all(|(next, previous)| next.carry_delay(previous));
            if same_filter {
                next.detector.level =
                    previous.detector.level * next.input_gain / previous.input_gain;
                next.reduction = next.curve_gain().max(next.gain_floor);
            }
        }
        if let (Some(next), Some(previous)) = (&mut self.gate, &previous.gate) {
            next.detector.level = previous.detector.level;
        }
    }

    pub(super) fn compression_gain_db(&self) -> f32 {
        self.compressor.as_ref().map_or(0.0, |compressor| {
            gain_db(1.0 - compressor.mix + compressor.mix * compressor.reduction)
        })
    }

    pub(super) fn compressor_detector_db(&self) -> Option<f32> {
        self.compressor
            .as_ref()
            .map(|compressor| gain_db(compressor.detector.level.max(db_gain(-96.0))))
    }

    pub(super) fn gate_gain_db(&self) -> f32 {
        self.gate.as_ref().map_or(0.0, |gate| gain_db(gate.gain()))
    }
}

fn gain_db(value: f64) -> f32 {
    (20.0 * value.log10()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    fn recipe() -> AudioTreatment {
        AudioTreatment {
            compressor_db: -20,
            compressor_ratio: 4.0,
            gate_db: -42,
            ..AudioTreatment::default()
        }
    }

    #[test]
    fn compressor_controls_leave_gate_timing_unchanged() {
        let mut original = Dynamics::new(&recipe(), RATE, 1).unwrap();
        let mut custom = Dynamics::new(
            &AudioTreatment {
                compressor_attack_ms: 100.0,
                compressor_release_ms: 300,
                ..recipe()
            },
            RATE,
            1,
        )
        .unwrap();
        for index in 0..4096 {
            let peak = if index < 1024 { 0.3 } else { 0.001 };
            original.gain(&[peak]);
            custom.gain(&[peak]);
            assert_eq!(original.gate_gain_db(), custom.gate_gain_db());
        }
        assert!(
            original.compressor_detector_db().unwrap() > custom.compressor_detector_db().unwrap()
        );
    }

    #[test]
    fn soft_knee_blends_into_the_hard_knee_response() {
        let mut hard = Dynamics::new(&recipe(), RATE, 1).unwrap();
        let mut soft = Dynamics::new(
            &AudioTreatment {
                compressor_knee_db: 12,
                ..recipe()
            },
            RATE,
            1,
        )
        .unwrap();
        for db in [-40.0, -26.0, -20.0, -14.0, -6.0] {
            for dynamics in [&mut hard, &mut soft] {
                let compressor = dynamics.compressor.as_mut().unwrap();
                compressor.detector.level = db_gain(db);
                compressor.reduction = compressor.curve_gain();
            }
            let hard_db = hard.compression_gain_db();
            let soft_db = soft.compression_gain_db();
            if db == -20.0 {
                assert!((soft_db + 1.125).abs() < 0.001);
                assert_eq!(hard_db, 0.0);
            } else {
                assert!((soft_db - hard_db).abs() < 0.001);
            }
        }
    }

    #[test]
    fn parallel_mix_bypass_range_and_delta_use_the_same_wet_signal() {
        let configured = AudioTreatment {
            compressor_enabled: Some(true),
            compressor_db: -24,
            compressor_ratio: 12.5,
            compressor_attack_ms: 0.05,
            compressor_makeup_db: 3.0,
            compressor_mix: Some(50),
            compressor_range_db: 6,
            ..AudioTreatment::default()
        };
        let mut treated = Dynamics::new(&configured, RATE, 2).unwrap();
        let mut difference = Dynamics::new(&configured, RATE, 2).unwrap();
        let frame = [0.5, 0.125];
        let expected = 0.5 + 0.5 * db_gain(-3.0);
        for _ in 0..512 {
            let sum = treated.gain(&frame) + difference.difference_gain(&frame);
            assert!((sum - 1.0).abs() < 1e-12);
        }
        assert!((treated.gain(&frame) - expected).abs() < 1e-12);

        let dry = AudioTreatment {
            compressor_mix: Some(0),
            ..configured.clone()
        };
        assert!(!dry.is_active() && !dry.needs_measurement());
        let mut dry_processor = Dynamics::new(&dry, RATE, 2).unwrap();
        assert_eq!(dry_processor.gain(&frame), 1.0);
        assert_eq!(dry_processor.difference_gain(&frame), 0.0);
        assert_eq!(dry_processor.compression_gain_db(), 0.0);

        let unity = AudioTreatment {
            compressor_ratio: 1.0,
            compressor_makeup_db: 0.0,
            ..configured
        };
        assert!(!unity.is_active() && !unity.needs_measurement());
    }

    #[test]
    fn sidechain_high_pass_ignores_loud_bass_but_triggers_on_another_channels_bright_tone() {
        let configured = AudioTreatment {
            compressor_db: -24,
            compressor_ratio: 4.0,
            compressor_sidechain_hz: 200,
            ..AudioTreatment::default()
        };
        let mut filtered = Dynamics::new(&configured, RATE, 2).unwrap();
        let mut broadband = Dynamics::new(
            &AudioTreatment {
                compressor_sidechain_hz: 0,
                ..configured
            },
            RATE,
            2,
        )
        .unwrap();
        let tone = |frame: i32, frequency: f64| {
            (std::f64::consts::TAU * f64::from(frame) * frequency / RATE).sin()
        };
        for frame in 0..48_000 {
            let samples = [0.7 * tone(frame, 30.0), 0.0];
            filtered.gain(&samples);
            broadband.gain(&samples);
        }
        assert!(filtered.compression_gain_db() > -0.1 && broadband.compression_gain_db() < -12.0);
        for frame in 0..24_000 {
            filtered.gain(&[0.7 * tone(frame, 30.0), 0.3 * tone(frame, 1800.0)]);
        }
        assert!(filtered.compression_gain_db() < -6.0);
    }

    #[test]
    fn maximum_release_seek_budget_decays_below_the_soft_knee() {
        let configured = AudioTreatment {
            compressor_enabled: Some(true),
            compressor_db: -60,
            compressor_ratio: 20.0,
            compressor_input_db: 24,
            compressor_knee_db: 24,
            compressor_release_ms: 2_000,
            ..AudioTreatment::default()
        };
        let mut live = Dynamics::new(&configured, RATE, 1).unwrap();
        for _ in 0..8_000 {
            live.gain(&[1.0]);
        }
        let budget = configured.compressor_warmup_frames(RATE as u64);
        for _ in 0..budget {
            live.gain(&[0.0]);
        }
        assert!(live.compressor_detector_db().unwrap() < -72.0);
        assert_eq!(live.compression_gain_db(), 0.0);
        assert_eq!(
            AudioTreatment {
                compressor_enabled: Some(false),
                ..configured
            }
            .compressor_warmup_frames(RATE as u64),
            0
        );
    }

    #[test]
    fn difference_plus_treated_matches_compressor_bypassed_signal() {
        let configured = AudioTreatment {
            compressor_knee_db: 8,
            ..recipe()
        };
        let mut treated = Dynamics::new(&configured, RATE, 1).unwrap();
        let mut difference = Dynamics::new(&configured, RATE, 1).unwrap();
        let mut bypassed = Dynamics::new(
            &AudioTreatment {
                compressor_db: 0,
                ..configured
            },
            RATE,
            1,
        )
        .unwrap();
        for frame in 0..4096 {
            let peak = if frame < 2048 { 0.5 } else { 0.002 };
            let reconstructed = treated.gain(&[peak]) + difference.difference_gain(&[peak]);
            assert!((reconstructed - bypassed.gain(&[peak])).abs() < 1e-12);
        }
    }
}
