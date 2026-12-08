use crate::{Hello, NoiseError};

/// Initiator-side handshake state.
#[derive(Debug)]
pub struct InitiatorHandshake;

/// Responder-side handshake state.
#[derive(Debug)]
pub struct ResponderHandshake;

/// Confirmed control-session keys and replay state.
#[derive(Debug)]
pub struct ControlSession;

/// Noise control-session state machine factory and codec boundary.
#[derive(Debug, Default)]
pub struct NoiseControl;

impl NoiseControl {
    /// Starts an initiator handshake. Implementation is intentionally pending.
    pub fn start_initiator(
        &mut self,
        _hello: Hello,
        _responder_static: &[u8; 32],
    ) -> Result<(InitiatorHandshake, Vec<u8>), NoiseError> {
        Err(NoiseError::Unimplemented)
    }

    /// Reads an initiator handshake as responder. Implementation is intentionally pending.
    pub fn read_init(&mut self, _frame: &[u8]) -> Result<(ResponderHandshake, Hello), NoiseError> {
        Err(NoiseError::Unimplemented)
    }

    /// Writes a responder handshake. Implementation is intentionally pending.
    pub fn write_response(
        &mut self,
        _handshake: ResponderHandshake,
    ) -> Result<(ControlSession, Vec<u8>), NoiseError> {
        Err(NoiseError::Unimplemented)
    }

    /// Reads a responder handshake. Implementation is intentionally pending.
    pub fn read_response(
        &mut self,
        _handshake: InitiatorHandshake,
        _frame: &[u8],
    ) -> Result<ControlSession, NoiseError> {
        Err(NoiseError::Unimplemented)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_link_contract::NodeId;

    #[test]
    fn handshake_methods_are_typed_placeholders() {
        let node = NodeId::from_bytes([8; 32]);
        let hello = Hello::new(node, 1, 1);
        let mut noise = NoiseControl;
        assert_eq!(
            noise.start_initiator(hello, &[9; 32]).unwrap_err(),
            NoiseError::Unimplemented,
            "case=start"
        );
        assert_eq!(
            noise.read_init(&[]).unwrap_err(),
            NoiseError::Unimplemented,
            "case=read_init"
        );
        assert_eq!(
            noise.write_response(ResponderHandshake).unwrap_err(),
            NoiseError::Unimplemented,
            "case=write_response"
        );
        assert_eq!(
            noise.read_response(InitiatorHandshake, &[]).unwrap_err(),
            NoiseError::Unimplemented,
            "case=read_response"
        );
        let _session_type: Option<ControlSession> = None;
    }
}
