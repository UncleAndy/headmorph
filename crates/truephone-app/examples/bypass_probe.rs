use std::path::Path;

use truephone_app::config::AppConfig;
use truephone_app::engine::Engine;
use truephone_app::models::resolve_profile;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).expect("config path");
    let config = AppConfig::load_or_default(Path::new(&path))?;
    let mut engine = Engine::new(&config)?;
    println!(
        "after new: state={:?} streaming={}",
        engine.state(),
        engine.is_streaming()
    );
    let profile = resolve_profile(&config)?;
    engine.start(&config, &profile)?;
    println!(
        "after start: state={:?} streaming={} latency={}",
        engine.state(),
        engine.is_streaming(),
        engine.latency_samples()
    );
    engine.stop();
    println!(
        "after stop: state={:?} streaming={}",
        engine.state(),
        engine.is_streaming()
    );
    for _ in 0..20 {
        engine.pump(std::time::Duration::from_millis(10));
    }
    println!("stats: {:?}", engine.stats());
    Ok(())
}
