//! Protocol conformance fixtures gated by the explicit `testkit` feature.

use crate::call::StreamedResponseWriter;
use crate::error::RpcError;
use crate::router::MethodRouter;
use lattice_reliable_contract::ReliableSendStream;
use serde::{Deserialize, Serialize};

/// Maximum `test.echo` request and successful response payload bytes.
pub const ECHO_MAX_DATA: usize = 4096;
/// Maximum `test.stream` chunk count.
pub const STREAM_MAX_COUNT: u32 = 1024;
/// Maximum `test.stream` chunk length.
pub const STREAM_MAX_CHUNK_LEN: u32 = 4096;

/// `test.echo` request payload (RT-4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EchoReq {
    data: Vec<u8>,
}

impl EchoReq {
    /// Creates a request. Oversized data is representable so the fixture can
    /// exercise the method-defined error response.
    #[must_use]
    pub fn new(data: Vec<u8>) -> Self {
        Self { data }
    }

    /// Borrows the bytes to echo.
    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Consumes the request and returns its bytes.
    #[must_use]
    pub fn into_data(self) -> Vec<u8> {
        self.data
    }
}

/// `test.echo` response payload; variant order is normative (RT-4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EchoResp {
    /// Echoes the request bytes verbatim.
    Ok {
        /// Bytes copied from the request.
        data: Vec<u8>,
    },
    /// Method-defined bounds failure; it is not a protocol reset.
    Err {
        /// Human-readable fixture error.
        message: String,
    },
}

/// `test.stream` request payload (RT-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamReq {
    count: u32,
    chunk_len: u32,
}

impl StreamReq {
    /// Creates a request. Out-of-bound values are representable so the fixture
    /// can exercise the method-defined error metadata.
    #[must_use]
    pub const fn new(count: u32, chunk_len: u32) -> Self {
        Self { count, chunk_len }
    }

    /// Number of chunks requested.
    #[must_use]
    pub const fn count(self) -> u32 {
        self.count
    }

    /// Length of each requested chunk.
    #[must_use]
    pub const fn chunk_len(self) -> u32 {
        self.chunk_len
    }
}

/// `test.stream` metadata frame; variant order is normative (RT-7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamMeta {
    /// Payload follows and has exactly `total_len` bytes.
    Meta {
        /// `count * chunk_len` from the request.
        total_len: u64,
    },
    /// Method-defined bounds failure; no payload bytes follow.
    Err {
        /// Human-readable fixture error.
        message: String,
    },
}

/// Executes the `test.echo` fixture contract.
#[must_use]
pub fn echo_fixture(request: EchoReq) -> EchoResp {
    let data = request.into_data();
    if data.len() > ECHO_MAX_DATA {
        EchoResp::Err {
            message: format!("data length {} exceeds {ECHO_MAX_DATA}", data.len()),
        }
    } else {
        EchoResp::Ok { data }
    }
}

/// Validates `test.stream` bounds and returns its total payload length.
pub fn stream_total_len(request: StreamReq) -> Result<u64, String> {
    if request.count() > STREAM_MAX_COUNT {
        return Err(format!(
            "count {} exceeds {STREAM_MAX_COUNT}",
            request.count()
        ));
    }
    if request.chunk_len() > STREAM_MAX_CHUNK_LEN {
        return Err(format!(
            "chunk length {} exceeds {STREAM_MAX_CHUNK_LEN}",
            request.chunk_len()
        ));
    }
    Ok(u64::from(request.count()) * u64::from(request.chunk_len()))
}

/// Installs the `test.echo` and `test.stream` fixture handlers.
///
/// This function exists only with the explicit `testkit` cargo feature, which
/// is the test-only mode switch for this shared crate (RT-1 and RT-11).
pub fn install_test_methods<S>(router: &mut MethodRouter<S>)
where
    S: ReliableSendStream + 'static,
{
    router.register_unary_typed("test.echo", |request: EchoReq| async move {
        Ok(echo_fixture(request))
    });
    router.register_streamed_typed("test.stream", |request, writer| {
        Box::pin(async move { serve_stream_fixture(request, writer).await })
    });
}

async fn serve_stream_fixture<S: ReliableSendStream>(
    request: StreamReq,
    writer: &mut StreamedResponseWriter<S>,
) -> Result<(), RpcError> {
    let total_len = match stream_total_len(request) {
        Ok(total_len) => total_len,
        Err(message) => {
            writer.write_metadata(&StreamMeta::Err { message }).await?;
            writer.finish()?;
            return Ok(());
        }
    };
    writer
        .write_metadata(&StreamMeta::Meta { total_len })
        .await?;
    write_stream_chunks(writer, request).await?;
    writer.finish()?;
    Ok(())
}

async fn write_stream_chunks<S: ReliableSendStream>(
    writer: &mut StreamedResponseWriter<S>,
    request: StreamReq,
) -> Result<(), RpcError> {
    for index in 0..request.count() {
        let byte = (index % 256) as u8;
        let chunk = vec![byte; request.chunk_len() as usize];
        writer.write_payload(&chunk).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::encode_postcard;

    #[test]
    fn fixture_enum_postcard_variant_order_is_exact() {
        let echo_ok = encode_postcard(&EchoResp::Ok { data: Vec::new() }).expect("encode");
        assert_eq!(echo_ok.as_ref(), &[0, 0], "case=echo-ok");
        let echo_err = encode_postcard(&EchoResp::Err {
            message: String::new(),
        })
        .expect("encode");
        assert_eq!(echo_err.as_ref(), &[1, 0], "case=echo-err");
        let stream_meta = encode_postcard(&StreamMeta::Meta { total_len: 0 }).expect("encode");
        assert_eq!(stream_meta.as_ref(), &[0, 0], "case=stream-meta");
        let stream_err = encode_postcard(&StreamMeta::Err {
            message: String::new(),
        })
        .expect("encode");
        assert_eq!(stream_err.as_ref(), &[1, 0], "case=stream-err");
    }

    #[test]
    fn echo_fixture_bounds_are_exact() {
        let at_max = echo_fixture(EchoReq::new(vec![1; ECHO_MAX_DATA]));
        assert_eq!(
            at_max,
            EchoResp::Ok {
                data: vec![1; ECHO_MAX_DATA]
            },
            "case=at-max"
        );
        let over_max = echo_fixture(EchoReq::new(vec![1; ECHO_MAX_DATA + 1]));
        assert!(matches!(over_max, EchoResp::Err { .. }), "case=over-max");
    }

    #[test]
    fn request_accessors_expose_exact_values() {
        let echo = EchoReq::new(b"abc".to_vec());
        assert_eq!(echo.data(), b"abc", "case=echo-data");
        assert_eq!(echo.into_data(), b"abc".to_vec(), "case=echo-into-data");
        let stream = StreamReq::new(3, 7);
        assert_eq!(stream.count(), 3, "case=stream-count");
        assert_eq!(stream.chunk_len(), 7, "case=stream-chunk-len");
    }

    #[test]
    fn stream_bounds_are_exact() {
        assert!(
            stream_total_len(StreamReq::new(STREAM_MAX_COUNT, STREAM_MAX_CHUNK_LEN)).is_ok(),
            "case=at-max"
        );
        assert!(
            stream_total_len(StreamReq::new(STREAM_MAX_COUNT + 1, 1)).is_err(),
            "case=count-over"
        );
        assert!(
            stream_total_len(StreamReq::new(1, STREAM_MAX_CHUNK_LEN + 1)).is_err(),
            "case=chunk-len-over"
        );
    }

    #[test]
    fn fixture_struct_postcard_layouts_are_exact() {
        let echo = encode_postcard(&EchoReq::new(b"a".to_vec())).expect("encode");
        assert_eq!(echo.as_ref(), &[1, b'a'], "case=echo-req");
        let stream = encode_postcard(&StreamReq::new(1, 2)).expect("encode");
        assert_eq!(stream.as_ref(), &[1, 2], "case=stream-req");
    }
}
