/// One TLV tag table for every v1 message (LP-15, LP-21, LP-22).
pub(crate) mod tag {
    pub(crate) const VERSION: u16 = 0x01;
    pub(crate) const FEATURES: u16 = 0x02;
    pub(crate) const JOURNAL: u16 = 0x03;
    pub(crate) const META: u16 = 0x04;
    pub(crate) const BUDGET: u16 = 0x05;
    pub(crate) const ARGV: u16 = 0x06;
    pub(crate) const ENV: u16 = 0x07;
    pub(crate) const CWD: u16 = 0x08;
    pub(crate) const COLS: u16 = 0x09;
    pub(crate) const ROWS: u16 = 0x0A;
    pub(crate) const OFFSET: u16 = 0x0B;
    pub(crate) const END_OFF: u16 = 0x0C;
    pub(crate) const PROC: u16 = 0x0D;
    pub(crate) const PID: u16 = 0x0E;
    pub(crate) const BYTES: u16 = 0x0F;
    pub(crate) const SIGNO: u16 = 0x10;
    pub(crate) const KIND: u16 = 0x11;
    pub(crate) const EXIT: u16 = 0x12;
    pub(crate) const CODE: u16 = 0x13;
    pub(crate) const MSG: u16 = 0x14;
    pub(crate) const JOURNAL_INFO: u16 = 0x15;
    pub(crate) const PROC_INFO: u16 = 0x16;
    pub(crate) const EPOCH: u16 = 0x17;
    pub(crate) const SEQ: u16 = 0x18;
    pub(crate) const START_SEQ: u16 = 0x19;
    pub(crate) const NEXT_SEQ: u16 = 0x1A;
    pub(crate) const TEMPLATE: u16 = 0x1B;
    pub(crate) const UPTO: u16 = 0x1C;
    pub(crate) const MODE: u16 = 0x1D;
    pub(crate) const NEW_START: u16 = 0x1E;
}

/// Version 1 request and reply type codes.
pub(crate) mod ty {
    pub(crate) const HELLO: u16 = 0x0001;
    pub(crate) const OPEN: u16 = 0x0002;
    pub(crate) const SPAWN: u16 = 0x0003;
    pub(crate) const LIST: u16 = 0x0004;
    pub(crate) const SUBSCRIBE: u16 = 0x0005;
    pub(crate) const UNSUBSCRIBE: u16 = 0x0006;
    pub(crate) const TRIM: u16 = 0x0007;
    pub(crate) const INPUT: u16 = 0x0008;
    pub(crate) const RESIZE: u16 = 0x0009;
    pub(crate) const SIGNAL: u16 = 0x000A;
    pub(crate) const DROP: u16 = 0x000B;
    pub(crate) const CLOSE: u16 = 0x000C;
    pub(crate) const WAIT: u16 = 0x000D;

    pub(crate) const R_HELLO: u16 = 0x8001;
    pub(crate) const R_OPENED: u16 = 0x8002;
    pub(crate) const R_SPAWNED: u16 = 0x8003;
    pub(crate) const R_JOURNALS: u16 = 0x8004;
    pub(crate) const R_ENTRY: u16 = 0x8005;
    pub(crate) const R_GAP: u16 = 0x8006;
    pub(crate) const R_TRIMMED: u16 = 0x8007;
    pub(crate) const R_DROPPED: u16 = 0x8008;
    pub(crate) const R_ERROR: u16 = 0x8009;
    pub(crate) const R_CLOSED: u16 = 0x800A;
    pub(crate) const R_WAITED: u16 = 0x800B;
    pub(crate) const R_INPUT_ACK: u16 = 0x800C;
}
