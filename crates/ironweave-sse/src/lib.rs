//! Bounded SSE byte framing shared by the HTTP model adapters.

use ironweave_core::ModelError;

/// A data-bearing SSE event ends at its blank line, independently of TCP chunk boundaries.
#[derive(Default)]
pub struct Frames {
    line: Vec<u8>,
    event: String,
    data: Vec<u8>,
    saw_cr: bool,
    started: bool,
}

pub struct Frame {
    pub event: String,
    pub data: Vec<u8>,
}

impl Frames {
    pub fn push(&mut self, byte: u8) -> Result<Option<Frame>, ModelError> {
        let follows_cr = std::mem::replace(&mut self.saw_cr, byte == b'\r');
        match byte {
            b'\n' if follows_cr => Ok(None),
            b'\r' | b'\n' => self.end_line(),
            _ => {
                if self.line.len() + self.data.len() + self.event.len() >= 16 * 1024 * 1024 {
                    return Err(ModelError::InvalidResponse {
                        reason: "SSE event exceeds buffer limit",
                    });
                }
                self.line.push(byte);
                Ok(None)
            }
        }
    }

    fn end_line(&mut self) -> Result<Option<Frame>, ModelError> {
        let line = std::str::from_utf8(&self.line).map_err(|_| ModelError::InvalidResponse {
            reason: "invalid SSE UTF-8",
        })?;
        let line = if self.started {
            line
        } else {
            line.strip_prefix('\u{feff}').unwrap_or(line)
        };
        self.started = true;
        let mut frame = None;
        if line.is_empty() {
            if self.data.pop().is_some() {
                // Remove the last data line's LF per the SSE grammar.
                frame = Some(Frame {
                    event: std::mem::take(&mut self.event),
                    data: std::mem::take(&mut self.data),
                });
            }
            self.event.clear();
        } else {
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => {
                    self.event.clear();
                    self.event.push_str(value);
                }
                "data" => {
                    self.data.extend_from_slice(value.as_bytes());
                    self.data.push(b'\n');
                }
                _ => (), // Comments, id, retry and unrecognized fields carry no response data.
            }
        }
        self.line.clear();
        Ok(frame)
    }
}
