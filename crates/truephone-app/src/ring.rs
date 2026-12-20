use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::error::{AppError, AppResult};

/// Lock-free single-producer/single-consumer ring buffer of `f32` samples.
///
/// The producer is the cpal capture callback and the consumer is the cpal
/// playback callback. The ring is allocated once in `new`; `push` and `pop`
/// never allocate or block.
pub struct SampleRing {
    slots: Box<[AtomicU32]>,
    mask: usize,
    produced: AtomicU64,
    consumed: AtomicU64,
}

impl SampleRing {
    /// Creates a ring whose capacity is `capacity` samples (a power of two).
    pub fn new(capacity: usize) -> AppResult<Self> {
        if capacity < 2 || !capacity.is_power_of_two() {
            return Err(AppError::new(
                "ring capacity must be a power of two of at least 2",
            ));
        }
        let slots = (0..capacity)
            .map(|_| AtomicU32::new(0))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Ok(Self {
            slots,
            mask: capacity - 1,
            produced: AtomicU64::new(0),
            consumed: AtomicU64::new(0),
        })
    }

    /// Capacity in samples.
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// Number of samples currently buffered.
    pub fn len(&self) -> usize {
        let produced = self.produced.load(Ordering::Acquire);
        let consumed = self.consumed.load(Ordering::Acquire);
        (produced - consumed) as usize
    }

    /// True when no samples are buffered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Pushes samples from the single producer; returns how many were written.
    ///
    /// Samples that do not fit are dropped (the producer never overwrites data
    /// the consumer has not read yet).
    pub fn push(&self, samples: &[f32]) -> usize {
        let consumed = self.consumed.load(Ordering::Acquire);
        let produced = self.produced.load(Ordering::Relaxed);
        let used = (produced - consumed) as usize;
        let free = self.capacity() - used;
        let count = samples.len().min(free);
        for (offset, &sample) in samples.iter().take(count).enumerate() {
            let index = ((produced as usize) + offset) & self.mask;
            self.slots[index].store(sample.to_bits(), Ordering::Relaxed);
        }
        self.produced
            .store(produced + count as u64, Ordering::Release);
        count
    }

    /// Pops samples for the single consumer; returns how many were read.
    pub fn pop(&self, output: &mut [f32]) -> usize {
        let produced = self.produced.load(Ordering::Acquire);
        let consumed = self.consumed.load(Ordering::Relaxed);
        let available = (produced - consumed) as usize;
        let count = output.len().min(available);
        for (offset, slot) in output.iter_mut().take(count).enumerate() {
            let index = ((consumed as usize) + offset) & self.mask;
            *slot = f32::from_bits(self.slots[index].load(Ordering::Relaxed));
        }
        self.consumed
            .store(consumed + count as u64, Ordering::Release);
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_capacity() {
        assert!(SampleRing::new(0).is_err());
        assert!(SampleRing::new(1).is_err());
        assert!(SampleRing::new(3).is_err());
    }

    #[test]
    fn push_pop_and_wrap_around() {
        let ring = SampleRing::new(8).expect("ring must build");
        assert!(ring.is_empty());
        let input: Vec<f32> = (0..6).map(|index| index as f32).collect();
        assert_eq!(ring.push(&input), 6);
        assert_eq!(ring.len(), 6);

        let mut first = [0.0_f32; 4];
        assert_eq!(ring.pop(&mut first), 4);
        assert_eq!(first, [0.0, 1.0, 2.0, 3.0]);
        assert_eq!(ring.len(), 2);

        let more: Vec<f32> = (10..16).map(|index| index as f32).collect();
        assert_eq!(ring.push(&more), 6);
        let mut second = [0.0_f32; 8];
        assert_eq!(ring.pop(&mut second), 8);
        assert_eq!(second, [4.0, 5.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0]);
        assert!(ring.is_empty());
    }

    #[test]
    fn full_ring_drops_new_samples_and_empty_ring_pops_nothing() {
        let ring = SampleRing::new(4).expect("ring must build");
        assert_eq!(ring.push(&[1.0, 2.0, 3.0, 4.0, 5.0]), 4);
        assert_eq!(ring.len(), 4);
        assert_eq!(ring.push(&[6.0]), 0);
        let mut output = [0.0_f32; 6];
        assert_eq!(ring.pop(&mut output), 4);
        assert_eq!(output, [1.0, 2.0, 3.0, 4.0, 0.0, 0.0]);
        assert_eq!(ring.pop(&mut output), 0);
    }
}
