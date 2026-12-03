//! Solve captcha image files and print `file<TAB>text<TAB>milliseconds`, one line each.
//!
//! ```text
//! cargo run --release -p sastrakit-captcha --example solve -- captcha1.png captcha2.png
//! ```

use std::time::Instant;

fn main() {
    for path in std::env::args().skip(1) {
        let start = Instant::now();
        let text = sastrakit_captcha::solve_captcha_file(&path).unwrap_or_default();
        println!(
            "{path}\t{text}\t{:.1}",
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
}
