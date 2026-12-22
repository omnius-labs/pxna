//! How the tests of several modules read what the image socket writes.
use testresult::TestResult;

use super::message::FrameHeader;

/// Splits a binary frame into its header and its chunk, as the web client does.
pub fn read_frame(frame: &[u8]) -> TestResult<(FrameHeader, &[u8])> {
    let (length, rest) = frame.split_at_checked(4).ok_or("the frame has no length")?;
    let (header, chunk) = rest
        .split_at_checked(u32::from_be_bytes(length.try_into()?) as usize)
        .ok_or("the frame ends inside its header")?;
    Ok((serde_json::from_slice(header)?, chunk))
}
