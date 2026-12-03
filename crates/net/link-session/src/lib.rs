#![doc = include_str!("../README.md")]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

pub mod budget;
pub mod crypto;
pub mod entropy;
pub mod fair;
pub mod noise;
pub mod origin;
mod replay;
pub mod session;

#[cfg(test)]
mod testkit;

#[cfg(test)]
mod tests {
    /// The crate imports no async runtime, QUIC, socket or clock (15-link.md › Edges).
    /// Paths, not words: comments may name what the crate stands under.
    #[test]
    fn crate_has_no_io_imports() {
        let sources = [
            ("lib.rs", include_str!("lib.rs")),
            ("budget.rs", include_str!("budget.rs")),
            ("crypto.rs", include_str!("crypto.rs")),
            ("entropy.rs", include_str!("entropy.rs")),
            ("fair.rs", include_str!("fair.rs")),
            ("noise.rs", include_str!("noise.rs")),
            ("origin.rs", include_str!("origin.rs")),
            ("replay.rs", include_str!("replay.rs")),
            ("session.rs", include_str!("session.rs")),
        ];
        let banned = [
            concat!("to", "kio::"),
            concat!("qu", "inn::"),
            concat!("qu", "inn_proto"),
            concat!("Udp", "Socket"),
            concat!("Instant", "::now"),
            concat!("SystemTime", "::now"),
        ];
        for (file, src) in sources {
            for word in banned {
                assert!(!src.contains(word), "case={file}: names {word}");
            }
        }
    }
}
