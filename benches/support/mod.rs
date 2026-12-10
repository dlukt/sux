use std::time::{Duration, Instant};

pub fn median_ns(operations: usize, mut run: impl FnMut()) -> f64 {
    for _ in 0..256 {
        run();
    }
    let mut samples = [0.0; 7];
    for sample in &mut samples {
        let start = Instant::now();
        let mut batches = 0;
        let elapsed = loop {
            for _ in 0..256 {
                run();
            }
            batches += 256;
            let elapsed = start.elapsed();
            if elapsed >= Duration::from_millis(25) {
                break elapsed;
            }
        };
        *sample = elapsed.as_secs_f64() * 1e9 / (batches * operations) as f64;
    }
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}
