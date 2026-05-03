use crate::error::{CoreError, Result};
use base64ct::{Base64UrlUnpadded, Encoding};

pub fn encode(bytes: &[u8]) -> String {
    Base64UrlUnpadded::encode_string(bytes)
}

pub fn decode(value: &str) -> Result<Vec<u8>> {
    Base64UrlUnpadded::decode_vec(value).map_err(|error| CoreError::InvalidBase64(error.to_string()))
}

pub fn decode_fixed<const N: usize>(value: &str) -> Result<[u8; N]> {
    let bytes = decode(value)?;
    if bytes.len() != N {
        return Err(CoreError::InvalidBase64(format!(
            "expected {} bytes, got {}",
            N,
            bytes.len()
        )));
    }
    let mut out = [0_u8; N];
    out.copy_from_slice(&bytes);
    Ok(out)
}
