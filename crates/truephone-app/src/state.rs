use std::fmt;

/// High-level state of the TruePhone application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppState {
    /// No audio processing is running.
    Idle,
    /// Capture, correction and playback are running.
    Running,
    /// Processing stopped because of an error (for example the output disappeared).
    Error(String),
}

/// Events that drive the application state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateEvent {
    /// User requested playback start.
    Start,
    /// User requested playback stop.
    Stop,
    /// The selected physical output disappeared while running.
    OutputLost(String),
    /// The user selected a new physical output after an error.
    OutputSelected,
    /// Playback could not be started (virtual nodes, profile, output config).
    StartFailed(String),
}

/// An event that is not valid in the current state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidTransition {
    /// State the machine was in.
    pub from: AppState,
    /// Event that was rejected.
    pub event: StateEvent,
}

impl fmt::Display for InvalidTransition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "event {:?} is not valid in state {:?}",
            self.event, self.from
        )
    }
}

impl std::error::Error for InvalidTransition {}

/// State machine for the playback lifecycle.
#[derive(Debug, Clone)]
pub struct StateMachine {
    state: AppState,
}

impl StateMachine {
    /// Creates a machine in the idle state.
    pub fn new() -> Self {
        Self {
            state: AppState::Idle,
        }
    }

    /// Current state.
    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Applies an event, returning the new state or an invalid-transition error.
    pub fn apply(&mut self, event: StateEvent) -> Result<&AppState, InvalidTransition> {
        let next = match (&self.state, &event) {
            (AppState::Idle, StateEvent::Start) => AppState::Running,
            (AppState::Idle, StateEvent::StartFailed(reason)) => AppState::Error(reason.clone()),
            (AppState::Idle, StateEvent::OutputLost(reason)) => AppState::Error(reason.clone()),
            (AppState::Running, StateEvent::Stop) => AppState::Idle,
            (AppState::Running, StateEvent::OutputLost(reason)) => AppState::Error(reason.clone()),
            (AppState::Error(_), StateEvent::OutputSelected) => AppState::Idle,
            _ => {
                return Err(InvalidTransition {
                    from: self.state.clone(),
                    event,
                });
            }
        };
        self.state = next;
        Ok(&self.state)
    }
}

impl Default for StateMachine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_stop_cycle() {
        let mut machine = StateMachine::new();
        assert_eq!(machine.state(), &AppState::Idle);
        assert_eq!(
            machine
                .apply(StateEvent::Start)
                .expect("start must succeed"),
            &AppState::Running
        );
        assert_eq!(
            machine.apply(StateEvent::Stop).expect("stop must succeed"),
            &AppState::Idle
        );
    }

    #[test]
    fn output_loss_enters_error_and_requires_output_selection() {
        let mut machine = StateMachine::new();
        machine
            .apply(StateEvent::Start)
            .expect("start must succeed");
        assert_eq!(
            machine
                .apply(StateEvent::OutputLost("device removed".to_string()))
                .expect("output loss must succeed"),
            &AppState::Error("device removed".to_string())
        );
        assert!(matches!(
            machine.state(),
            AppState::Error(message) if message == "device removed"
        ));
        // Starting again without selecting an output is not allowed.
        assert!(machine.apply(StateEvent::Start).is_err());
        assert!(matches!(machine.state(), AppState::Error(_)));
        assert_eq!(
            machine
                .apply(StateEvent::OutputSelected)
                .expect("selection must succeed"),
            &AppState::Idle
        );
        assert_eq!(
            machine
                .apply(StateEvent::Start)
                .expect("start must succeed"),
            &AppState::Running
        );
    }

    #[test]
    fn output_loss_while_idle_passthrough_enters_error() {
        let mut machine = StateMachine::new();
        assert!(matches!(
            machine
                .apply(StateEvent::OutputLost("lost".to_string()))
                .expect("output loss must succeed"),
            AppState::Error(message) if message == "lost"
        ));
    }

    #[test]
    fn start_failure_enters_error_from_idle() {
        let mut machine = StateMachine::new();
        assert_eq!(
            machine
                .apply(StateEvent::StartFailed("virtual sink failed".to_string()))
                .expect("start failure must succeed"),
            &AppState::Error("virtual sink failed".to_string())
        );
        assert!(machine.apply(StateEvent::Start).is_err());
        assert_eq!(
            machine
                .apply(StateEvent::OutputSelected)
                .expect("selection must succeed"),
            &AppState::Idle
        );
    }

    #[test]
    fn invalid_transitions_leave_state_unchanged() {
        let mut machine = StateMachine::new();
        assert!(machine.apply(StateEvent::Stop).is_err());
        assert!(machine.apply(StateEvent::OutputSelected).is_err());
        assert_eq!(machine.state(), &AppState::Idle);

        machine
            .apply(StateEvent::Start)
            .expect("start must succeed");
        assert!(machine.apply(StateEvent::Start).is_err());
        assert!(machine.apply(StateEvent::OutputSelected).is_err());
        assert_eq!(machine.state(), &AppState::Running);
    }
}
