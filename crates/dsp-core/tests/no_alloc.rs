use std::alloc::System;

use dsp_core::StreamingConvolver;
use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};

#[global_allocator]
static GLOBAL: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

#[test]
fn process_flush_and_reset_do_not_allocate() {
    let fir: Vec<f64> = (0..2_048)
        .map(|index| {
            let sign = if index % 2 == 0 { 1.0 } else { -1.0 };
            sign * 0.5 * (-(index as f64) / 200.0).exp()
        })
        .collect();
    let mut convolver = StreamingConvolver::new(&fir).expect("convolver must build");
    let input = vec![0.1_f32; 1_000];
    let mut output = vec![0.0_f32; input.len()];
    let mut tail = vec![0.0_f32; convolver.latency_samples() + fir.len() - 1];

    let region = Region::new(GLOBAL);
    convolver
        .process(&input, &mut output)
        .expect("process must succeed");
    convolver.flush(&mut tail).expect("flush must succeed");
    convolver.reset();
    let stats = region.change();
    assert_eq!(
        stats.allocations, 0,
        "audio path allocated {} time(s)",
        stats.allocations
    );
    assert_eq!(
        stats.reallocations, 0,
        "audio path reallocated {} time(s)",
        stats.reallocations
    );

    // The counter itself must see a deliberate allocation.
    let region = Region::new(GLOBAL);
    let probe = vec![1_u8; 64];
    std::hint::black_box(&probe);
    assert!(
        region.change().allocations > 0,
        "allocation counter is not active"
    );
}
