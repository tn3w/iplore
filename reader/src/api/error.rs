// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{fmt, io};

/// Why a request failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The API answered with an error, like `unknown` or `invalid_address`.
    Api { status: u16, code: String, message: String },
    /// The server could not be reached.
    Network(io::Error),
    /// A downloaded file could not be written.
    File(io::Error),
    /// The answer was not the expected JSON.
    Decode(serde_json::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Api { code, message, .. } => write!(formatter, "{code}: {message}"),
            Error::Network(error) => write!(formatter, "network error: {error}"),
            Error::File(error) => write!(formatter, "file error: {error}"),
            Error::Decode(error) => write!(formatter, "invalid response: {error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Api { .. } => None,
            Error::Network(error) | Error::File(error) => Some(error),
            Error::Decode(error) => Some(error),
        }
    }
}
