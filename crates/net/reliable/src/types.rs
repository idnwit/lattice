/// Why one side intentionally closes a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    /// The peer is not allowed here.
    Refused,
    /// The local side is done with the connection.
    Done,
}
