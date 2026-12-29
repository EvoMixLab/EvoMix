use std::io;

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

fn read_random_16() -> io::Result<[u8; 16]> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes)
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(HEX_DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(HEX_DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

/// Reads 16 bytes from the operating system's random source as 32 lowercase hex characters.
pub fn random_hex() -> io::Result<String> {
    Ok(encode_hex(&read_random_16()?))
}

/// Generates a random RFC 4122 version 4 UUID string.
pub fn random_uuid_v4() -> io::Result<String> {
    let mut bytes = read_random_16()?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = encode_hex(&bytes);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

/// Opaque synthetic `toolCallId` for a `PermissionRequest` that could not be paired.
pub(crate) fn random_call_id() -> io::Result<String> {
    Ok(format!("call_{}", encode_hex(&read_random_16()?)))
}
