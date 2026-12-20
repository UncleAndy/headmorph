//! Control of the physical output volume through WirePlumber's `wpctl`.

use std::process::Command;
#[cfg(target_os = "linux")]
use std::sync::mpsc;
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

use crate::error::{AppError, AppResult};

/// Parses the level from `wpctl get-volume` output (`Volume: 0.42 [MUTED]`).
pub fn parse_wpctl_volume(output: &str) -> AppResult<f32> {
    output
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|value| value.is_finite() && *value >= 0.0)
        .ok_or_else(|| AppError::new(format!("cannot parse wpctl volume: {output}")))
}

/// Reads the current linear volume of a PipeWire node.
pub fn get_output_volume(node_id: u32) -> AppResult<f32> {
    let output = run_wpctl_sync("wpctl", &["get-volume", &node_id.to_string()])?;
    parse_wpctl_volume(&output)
}

/// Sets the linear volume of a PipeWire node (0.0..=1.0).
pub fn set_output_volume(node_id: u32, volume: f32) -> AppResult<()> {
    if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
        return Err(AppError::new(format!(
            "output volume {volume} is outside 0.0..=1.0"
        )));
    }
    let node = node_id.to_string();
    let value = format!("{volume:.4}");
    run_wpctl_sync("wpctl", &["set-volume", &node, &value])?;
    Ok(())
}

fn run_wpctl_sync(program: &str, args: &[&str]) -> AppResult<String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| AppError::new(format!("failed to run {program}: {error}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::new(format!(
            "{program} {} failed ({}): {}",
            args.join(" "),
            output.status,
            stderr.trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Runs `wpctl` with arguments while pumping the caller's PipeWire main loop.
///
/// WirePlumber needs the application's PipeWire loop serviced while it handles
/// control requests; blocking the main thread deadlocks the request.
#[cfg(target_os = "linux")]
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

/// `wpctl`/PipeWire volume control is not available outside Linux.
#[cfg(not(target_os = "linux"))]
pub fn run_wpctl_with_pump<F: FnMut()>(args: &[String], _pump: F) -> AppResult<String> {
    Err(AppError::new(format!(
        "wpctl volume control is only available on Linux/PipeWire (requested: {})",
        args.join(" ")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_volume_output_and_rejects_garbage() {
        assert!((parse_wpctl_volume("Volume: 0.42 [MUTED]\n").unwrap() - 0.42).abs() < 1.0e-6);
        assert!(parse_wpctl_volume("Volume: nope\n").is_err());
    }

    #[test]
    fn set_volume_rejects_out_of_range_values() {
        assert!(set_output_volume(1, -0.1).is_err());
        assert!(set_output_volume(1, 1.1).is_err());
        assert!(set_output_volume(1, f32::NAN).is_err());
    }

    #[test]
    fn reports_missing_wpctl() {
        let error =
            run_wpctl_sync("/nonexistent/wpctl", &["get-volume", "78"]).expect_err("must fail");
        assert!(error.to_string().contains("failed to run"));
    }

    #[cfg(unix)]
    #[test]
    fn accepts_successful_command() {
        run_wpctl_sync("true", &["set-volume", "78", "0.5"])
            .expect("true must be accepted as a stand-in command");
    }
}
