//! Control of the physical output volume through WirePlumber's `wpctl`.

use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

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

/// Runs `wpctl` with arguments while pumping the caller's PipeWire main loop.
///
/// WirePlumber needs the application's PipeWire loop serviced while it handles
/// control requests; blocking the main thread deadlocks the request.
pub fn run_wpctl_with_pump<F: FnMut()>(args: &[String], mut pump: F) -> AppResult<String> {
    let args = args.to_vec();
    let (sender, receiver) = mpsc::channel();
    let command_args = args.clone();
    std::thread::spawn(move || {
        let output = Command::new("wpctl").args(&command_args).output();
        let _ = sender.send(output);
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        pump();
        match receiver.try_recv() {
            Ok(Ok(output)) => {
                if output.status.success() {
                    return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
                }
                return Err(AppError::new(format!(
                    "wpctl {} failed: {}",
                    args.join(" "),
                    String::from_utf8_lossy(&output.stderr).trim()
                )));
            }
            Ok(Err(error)) => return Err(AppError::new(format!("failed to run wpctl: {error}"))),
            Err(mpsc::TryRecvError::Empty) => {
                if Instant::now() >= deadline {
                    return Err(AppError::new("wpctl timed out"));
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                return Err(AppError::new("wpctl worker stopped"));
            }
        }
    }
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
