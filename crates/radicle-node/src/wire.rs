//! iroh protocol identifiers and Gossip framing.

use bytes::Buf as _;
use iroh::endpoint::{RecvStream, SendStream};
use radicle_protocol::service::Message;
use radicle_protocol::wire::{self};
use radicle_varint::BufMutExt as _;

/// Gossip codec failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("noq write error: {0}")]
    NoqWrite(#[from] iroh::endpoint::WriteError),
    #[error("noq read exact error: {0}")]
    NoqReadExact(#[from] iroh::endpoint::ReadExactError),
    #[error("gossip message length {0} exceeds the 1 MiB limit")]
    Oversized(usize),
    #[error("invalid gossip message: {0}")]
    Decode(#[from] wire::Error),
    #[error("gossip record contains {0} trailing bytes")]
    Trailing(usize),
}

/// Write one length-delimited Gossip message and return the encoded byte count,
/// including its QUIC-varint framing.
pub async fn write_message(send: &mut SendStream, message: &Message) -> Result<usize, Error> {
    let payload = wire::Encode::encode_to_vec(message);

    let prefix =
        radicle_varint::VarInt::new(payload.len() as u64).expect("1 MiB fits in a QUIC varint");
    let mut buf = Vec::with_capacity(8);
    buf.put_uvar(prefix);

    send.write_all(&buf).await?;
    send.write_all(&payload).await?;
    Ok(buf.len() + payload.len())
}

/// Read one length-delimited Gossip message. Oversized lengths are rejected
/// before allocating their payload. The returned count includes framing.
pub async fn read_message(recv: &mut RecvStream) -> Result<(Message, usize), Error> {
    let (len, prefix_len) = read_varint(recv).await?;
    let len = checked_payload_len(len)?;
    let mut payload = vec![0; len];
    recv.read_exact(&mut payload).await?;
    let mut bytes = payload.as_slice();
    let message = wire::Decode::decode(&mut bytes)?;
    if bytes.has_remaining() {
        return Err(Error::Trailing(bytes.remaining()));
    }
    Ok((message, prefix_len + len))
}

fn checked_payload_len(len: u64) -> Result<usize, Error> {
    match usize::try_from(len) {
        Ok(len) if len <= wire::MAX_MESSAGE_SIZE => Ok(len),
        Ok(len) => Err(Error::Oversized(len)),
        Err(_) => Err(Error::Oversized(usize::MAX)),
    }
}

async fn read_varint(recv: &mut RecvStream) -> Result<(u64, usize), Error> {
    let mut tmp = [0u8; 8];

    // Read the first byte.
    recv.read_exact(&mut tmp[..1]).await?;

    // Check the length of the integer based on the first two bits.
    let len = 1 << usize::from(tmp[0] >> 6);

    // Clear length bits.
    tmp[0] &= 0b0011_1111;

    // Short-circuit if no further read is required.
    if len == 1 {
        return Ok((u64::from(tmp[0]), len));
    }

    // Read the remaining bytes of the integer.
    recv.read_exact(&mut tmp[1..len]).await?;

    let value = match len {
        2 => u64::from(u16::from_be_bytes([tmp[0], tmp[1]])),
        4 => u64::from(u32::from_be_bytes([tmp[0], tmp[1], tmp[2], tmp[3]])),
        8 => u64::from_be_bytes(tmp),
        _ => unreachable!(),
    };

    Ok((value, len))
}

#[cfg(test)]
mod tests {
    use iroh::endpoint::presets;
    use iroh::{Endpoint, RelayMode};
    use radicle::test::arbitrary;

    use super::*;

    const ALPN: &[u8] = b"radicle/gossip/1";

    async fn endpoint() -> Endpoint {
        Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn messages_roundtrip_in_order_over_one_stream() {
        let messages = (0..64)
            .map(|_| arbitrary::r#gen::<Message>(16))
            .collect::<Vec<_>>();
        let local = endpoint().await;
        let remote = endpoint().await;
        let (connection, accepted) = tokio::join!(local.connect(remote.addr(), ALPN), async {
            remote.accept().await.unwrap().await.unwrap()
        });
        let connection = connection.unwrap();

        let writer = tokio::spawn({
            let messages = messages.clone();
            async move {
                let (mut send, _recv) = connection.open_bi().await.unwrap();
                let mut written = Vec::new();
                for message in &messages {
                    written.push(write_message(&mut send, message).await.unwrap());
                }
                send.finish().unwrap();
                (connection, written)
            }
        });
        let (_send, mut recv) = accepted.accept_bi().await.unwrap();
        let mut received = Vec::new();
        let mut read = Vec::new();
        for _ in &messages {
            let (message, bytes) = read_message(&mut recv).await.unwrap();
            received.push(message);
            read.push(bytes);
        }
        let (_connection, written) = writer.await.unwrap();

        assert_eq!(received, messages);
        assert_eq!(read, written);
        assert!(matches!(
            read_message(&mut recv).await,
            Err(Error::NoqReadExact(_))
        ));

        local.close().await;
        remote.close().await;
    }

    #[test]
    fn payload_len_rejects_oversized() {
        let max = wire::MAX_MESSAGE_SIZE as u64;

        assert_eq!(checked_payload_len(max).unwrap(), wire::MAX_MESSAGE_SIZE);
        assert!(matches!(
            checked_payload_len(max + 1),
            Err(Error::Oversized(_))
        ));
        assert!(matches!(
            checked_payload_len(u64::MAX >> 2),
            Err(Error::Oversized(_))
        ));
    }
}
