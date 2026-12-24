//! The contract a payload carries, as the schema of its Zenoh encoding:
//! `application/postcard;power@2`, or `...;power@2#<shape>` when the version
//! has a locked shape.
//!
//! Core frames the payloads of these links in its inline envelope header.
//! The connector moves that header into the encoding and back, so the payload
//! on the wire is the value alone. The encoding rather than the attachment:
//! Zenoh's storages keep a sample's payload, encoding and timestamp only.

use std::format;
use std::string::{String, ToString};
use std::vec::Vec;

use aimdb_core::envelope::{name_id, ContractRef, Envelope, HeaderWriter, PayloadCodec};
use zenoh::bytes::Encoding;

/// Link config key holding the contract name of a link whose version travels
/// in the encoding.
pub(crate) const CONTRACT_KEY: &str = "zenoh.contract";

/// The longest header of envelope format 1, with contract, shape and codec.
const HEADER_MAX: usize = 32;

/// The last value of `key` in a link's options.
pub(crate) fn option<'a>(options: &'a [(String, String)], key: &str) -> Option<&'a str> {
    options
        .iter()
        .rev()
        .find(|(k, _)| k == key)
        .map(|(_, value)| value.as_str())
}

/// Whether `name` can be written before `@<version>` and read back.
pub(crate) fn is_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('#')
}

fn media_type(codec: PayloadCodec) -> Option<&'static str> {
    match codec {
        PayloadCodec::Json => Some("application/json"),
        PayloadCodec::Postcard => Some("application/postcard"),
        PayloadCodec::Cdr => Some("application/cdr"),
        PayloadCodec::Unspecified => Some("zenoh/bytes"),
        _ => None,
    }
}

fn codec(media_type: &str) -> Option<PayloadCodec> {
    match media_type {
        "application/json" | "text/json" => Some(PayloadCodec::Json),
        "application/postcard" => Some(PayloadCodec::Postcard),
        "application/cdr" => Some(PayloadCodec::Cdr),
        "zenoh/bytes" => Some(PayloadCodec::Unspecified),
        _ => None,
    }
}

/// Splits an inline frame of contract `name` into its encoding and payload.
pub(crate) fn unframe<'a>(name: &str, frame: &'a [u8]) -> Result<(Encoding, &'a [u8]), String> {
    let envelope = Envelope::parse(frame).map_err(|e| e.to_string())?;
    let contract = envelope.contract();
    let media_type = media_type(envelope.codec())
        .ok_or_else(|| format!("no media type for {:?}", envelope.codec()))?;
    let schema = match contract.shape() {
        Some(shape) => format!("{name}@{}#{shape:016x}", contract.version()),
        None => format!("{name}@{}", contract.version()),
    };
    let encoding = Encoding::from(media_type).with_schema(schema);
    Ok((encoding, envelope.payload()))
}

fn contract(encoding: &Encoding) -> Option<(ContractRef, PayloadCodec)> {
    let text = encoding.to_string();
    let (media_type, schema) = text.split_once(';')?;
    let (schema, shape) = match schema.split_once('#') {
        Some((schema, shape)) => (schema, Some(u64::from_str_radix(shape, 16).ok()?)),
        None => (schema, None),
    };
    let (name, version) = schema.rsplit_once('@')?;
    if name.is_empty() {
        return None;
    }
    let contract = ContractRef::new(name_id(name), version.parse().ok()?, shape);
    Some((contract, codec(media_type)?))
}

/// The inline frame of a payload whose encoding names a contract version, or
/// `None` when it names none this connector can read.
pub(crate) fn frame(encoding: &Encoding, payload: &[u8]) -> Option<Vec<u8>> {
    let (contract, codec) = contract(encoding)?;
    let mut header = [0; HEADER_MAX];
    let len = HeaderWriter::new(&mut header)
        .contract(contract)
        .codec(codec)
        .finish()
        .ok()?;
    let mut frame = Vec::with_capacity(len + payload.len());
    frame.extend_from_slice(&header[..len]);
    frame.extend_from_slice(payload);
    Some(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_survives_the_encoding() {
        for (codec, shape, text) in [
            (PayloadCodec::Postcard, None, "application/postcard;power@7"),
            (PayloadCodec::Json, None, "application/json;power@7"),
            (
                PayloadCodec::Cdr,
                Some(u64::MAX),
                "application/cdr;power@7#ffffffffffffffff",
            ),
            (
                PayloadCodec::Unspecified,
                Some(1),
                "zenoh/bytes;power@7#0000000000000001",
            ),
        ] {
            let mut header = [0; HEADER_MAX];
            let len = HeaderWriter::new(&mut header)
                .contract(ContractRef::new(name_id("power"), 7, shape))
                .codec(codec)
                .finish()
                .unwrap();
            let original = [&header[..len], b"payload"].concat();
            let (encoding, payload) = unframe("power", &original).unwrap();
            assert_eq!(encoding.to_string(), text);
            assert_eq!(payload, b"payload");
            assert_eq!(frame(&encoding, payload).unwrap(), original);
        }
    }

    #[test]
    fn the_longest_header_fits() {
        let encoding = format!("application/postcard;power@{}#{:x}", u32::MAX, u64::MAX);
        assert!(frame(&Encoding::from(encoding), &[]).is_some());
    }

    #[test]
    fn other_encodings_name_no_contract() {
        for encoding in [
            "zenoh/bytes",
            "application/postcard",
            "application/postcard;power",
            "application/postcard;@1",
            "application/postcard;power@",
            "application/postcard;power@-1",
            "application/postcard;power@4294967296",
            "application/postcard;power@1#",
            "application/postcard;power@1#xyz",
            "application/cbor;power@1",
            "text/plain;utf-8",
        ] {
            assert!(
                frame(&Encoding::from(encoding), &[1]).is_none(),
                "{encoding}"
            );
        }
    }
}
