//! Control of the physical output volume through WirePlumber's `wpctl`.

use std::process::Command;

use crate::error::{AppError, AppResult};

/// Sets the PipeWire node of the selected physical output to maximum volume.
///
/// The system volume slider controls whichever sink is the default (the
/// virtual TruePhone sink while the application is running), so the physical
/// output keeps its previously stored volume. Raising it at start prevents a
/// hidden attenuation below the application's preamp.
pub fn maximize_output_volume(node_id: u32) -> AppResult<()> {
    maximize_with("wpctl", node_id)
}

fn maximize_with(program: &str, node_id: u32) -> AppResult<()> {
    let node = node_id.to_string();
    let output = Command::new(program)
        .args(["set-volume", node.as_str(), "1.0"])
        .output()
        .map_err(|error| AppError::new(format!("failed to run {program}: {error}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::new(format!(
            "{program} set-volume {node} 1.0 failed ({}): {}",
            output.status,
            stderr.trim()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_missing_wpctl() {
        let error = maximize_with("/nonexistent/wpctl", 78).expect_err("must fail");
        assert!(error.to_string().contains("failed to run"));
    }

    #[test]
    fn accepts_successful_command() {
        maximize_with("true", 78).expect("true must be accepted as a stand-in command");
    }
}
