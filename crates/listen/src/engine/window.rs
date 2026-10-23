//! Which audio each encoder step hears, and which of its frames are new:
//! NeMo's chunked streaming loop, as FluidAudio's `UnifiedStreamingWindower`
//! keeps it.
//!
//! The first step waits for a chunk and its right context, each later step
//! for one more chunk. Every step encodes the window ending at the audio
//! heard so far, and its frames not yet decoded, short of the right context
//! held back for the next step to hear again with more audio after it, are
//! new. Unified decodes just those; v3 decodes the whole window again and
//! types what lies before the right context (see `tdt`).

use std::ops::Range;

/// Samples per encoder frame: 80 ms at 16 kHz.
pub const FRAME_SAMPLES: usize = 1280;

/// The encoder's window in encoder frames: baked into each of Unified's
/// exports, chosen for v3's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub left: usize,
    pub chunk: usize,
    pub right: usize,
}

/// The frames of v3's batch export that fit its 15 s input: 187 of 80 ms,
/// 239,360 samples, the encoder's 240,000 less the part of a frame left over.
const V3_FRAMES: usize = 187;

impl Layout {
    /// A window for Parakeet TDT v3, which takes 15 s whatever it is given:
    /// `chunk` new frames a step and `right` held back, the rest of the 15 s
    /// left context.
    pub const fn v3(chunk: usize, right: usize) -> Layout {
        Layout {
            left: V3_FRAMES - chunk - right,
            chunk,
            right,
        }
    }

    pub fn window_samples(self) -> usize {
        (self.left + self.chunk + self.right) * FRAME_SAMPLES
    }

    fn chunk_samples(self) -> usize {
        self.chunk * FRAME_SAMPLES
    }

    fn right_samples(self) -> usize {
        self.right * FRAME_SAMPLES
    }
}

/// One encoder step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The samples, by their index since the dictation began, that go at
    /// the head of the window; the rest of it is silence.
    pub start: usize,
    pub end: usize,
    /// The encoder frame the window starts at.
    pub start_frame: usize,
    /// Encoder frames at the end not decoded yet: the right context, or
    /// none at the last step.
    pub holdback: usize,
}

#[derive(Debug)]
pub struct Windower {
    layout: Layout,
    /// Samples given to the encoder so far.
    consumed: usize,
    /// Encoder frames decoded so far.
    decoded: usize,
    /// The last window, which holds nothing back, has been planned. It is
    /// planned once, so the end never hangs on the encoder's own count.
    flushed: bool,
}

impl Windower {
    pub fn new(layout: Layout) -> Windower {
        Windower {
            layout,
            consumed: 0,
            decoded: 0,
            flushed: false,
        }
    }

    pub fn consumed(&self) -> usize {
        self.consumed
    }

    pub fn reset(&mut self) {
        *self = Windower::new(self.layout);
    }

    /// The next step, given `total` samples heard, or `None` until enough
    /// audio has come; with `last`, the steps that hear out the rest.
    pub fn next(&mut self, total: usize, last: bool) -> Option<Plan> {
        if self.flushed {
            return None;
        }
        let feed = if self.consumed == 0 {
            self.layout.chunk_samples() + self.layout.right_samples()
        } else {
            self.layout.chunk_samples()
        };
        let consumed = if self.consumed + feed <= total {
            self.consumed + feed
        } else if last && total > self.consumed {
            total
        } else if last && total > 0 && self.consumed == total {
            // The audio ended on a chunk's edge: nothing new to hear, but the
            // right context held back last step is still to be decoded.
            total
        } else {
            return None;
        };
        let is_last = last && consumed >= total;
        if is_last {
            self.flushed = true;
        }
        let start = consumed.saturating_sub(self.layout.window_samples());
        // Round up to a frame, so the window never overflows.
        let start = start.div_ceil(FRAME_SAMPLES) * FRAME_SAMPLES;
        self.consumed = consumed;
        Some(Plan {
            start,
            end: consumed,
            start_frame: start / FRAME_SAMPLES,
            holdback: if is_last { 0 } else { self.layout.right },
        })
    }

    /// The window's frames to decode, given how many the encoder says are
    /// valid; `None` if none are new.
    pub fn decode_range(&mut self, encoder_frames: usize, plan: &Plan) -> Option<Range<usize>> {
        let start = self.decoded.checked_sub(plan.start_frame)?;
        let end = encoder_frames.checked_sub(plan.holdback)?;
        if end <= start {
            return None;
        }
        self.decoded += end - start;
        Some(start..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUT: Layout = Layout {
        left: 70,
        chunk: 7,
        right: 7,
    };

    /// The frames the encoder reports for `samples` of audio: one per 80 ms,
    /// a partial frame counting, as the subsampling rounds up.
    fn encoder_frames(samples: usize) -> usize {
        (samples / 160).div_ceil(8)
    }

    /// Run a stream of `total` samples, `step` at a time, and return the
    /// global frames decoded, in order.
    fn decoded_frames(total: usize, step: usize) -> Vec<usize> {
        let mut windower = Windower::new(LAYOUT);
        let mut frames = Vec::new();
        let mut heard = 0;
        let mut run = |windower: &mut Windower, heard: usize, last: bool| {
            while let Some(plan) = windower.next(heard, last) {
                assert!(plan.end - plan.start <= LAYOUT.window_samples());
                assert_eq!(plan.start % FRAME_SAMPLES, 0);
                let valid = encoder_frames(plan.end - plan.start);
                if let Some(range) = windower.decode_range(valid, &plan) {
                    frames.extend(range.map(|t| plan.start_frame + t));
                }
            }
        };
        while heard < total {
            heard = (heard + step).min(total);
            run(&mut windower, heard, false);
        }
        run(&mut windower, heard, true);
        frames
    }

    #[test]
    fn the_first_step_waits_for_a_chunk_and_its_right_context() {
        let mut windower = Windower::new(LAYOUT);
        assert_eq!(windower.next(14 * FRAME_SAMPLES - 1, false), None);
        let plan = windower.next(14 * FRAME_SAMPLES, false).unwrap();
        assert_eq!((plan.start, plan.end, plan.holdback), (0, 14 * 1280, 7));
        assert_eq!(windower.decode_range(14, &plan), Some(0..7));
        // Then one chunk at a time.
        assert_eq!(windower.next(21 * FRAME_SAMPLES - 1, false), None);
        let plan = windower.next(21 * FRAME_SAMPLES, false).unwrap();
        assert_eq!(windower.decode_range(21, &plan), Some(7..14));
    }

    #[test]
    fn every_frame_is_decoded_once_and_in_order() {
        for total in [
            0,
            1,
            1279,
            1280,
            5000,
            14 * 1280,
            21 * 1280,
            160_000,
            187_123,
        ] {
            for step in [1280, 1600, 16_000] {
                let frames = decoded_frames(total, step);
                let expected: Vec<usize> = (0..encoder_frames(total)).collect();
                assert_eq!(frames, expected, "{total} samples in steps of {step}");
            }
        }
    }

    #[test]
    fn a_long_stream_slides_the_window() {
        let mut windower = Windower::new(LAYOUT);
        let mut plan = None;
        let mut heard = 0;
        while heard < 20 * 16_000 {
            heard += 1280;
            while let Some(p) = windower.next(heard, false) {
                windower.decode_range(encoder_frames(p.end - p.start), &p);
                plan = Some(p);
            }
        }
        let plan = plan.unwrap();
        assert_eq!(plan.end - plan.start, LAYOUT.window_samples());
        assert!(plan.start_frame > 0);
    }

    #[test]
    fn a_v3_layout_fills_the_15_s_export() {
        let layout = Layout::v3(12, 6);
        assert_eq!(layout.left, 169);
        assert_eq!(layout.window_samples(), 239_360);
    }

    #[test]
    fn the_last_window_is_planned_once() {
        let mut windower = Windower::new(LAYOUT);
        assert!(windower.next(14 * FRAME_SAMPLES, true).is_some());
        assert_eq!(windower.next(14 * FRAME_SAMPLES, true), None);
        windower.reset();
        assert_eq!(windower.next(0, true), None);
    }
}
