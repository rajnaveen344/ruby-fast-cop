use encoding_rs::{Encoding, SHIFT_JIS};
use regex::Regex;
use std::borrow::Cow;
use std::path::Path;
use std::sync::OnceLock;

use crate::offense::Offense;
use crate::{Error, Result};

pub(crate) struct SourceFile {
    pub text: String,
    pub syntax_error: Option<String>,
    codec: SourceCodec,
}

struct MagicEncoding {
    label: String,
    start: usize,
    end: usize,
}

#[derive(Clone, Copy)]
enum SourceCodec {
    Utf8,
    Ascii,
    Binary,
    Other(&'static Encoding),
}

impl SourceFile {
    pub(crate) fn read(path: &Path) -> Result<Self> {
        Self::from_bytes(std::fs::read(path)?)
    }

    pub(crate) fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        let magic_encoding = magic_encoding(&bytes);
        let codec = match magic_encoding
            .as_ref()
            .map(|encoding| encoding.label.as_str())
        {
            None => SourceCodec::Utf8,
            Some(label) => match normalize_encoding(label) {
                Some(codec) => codec,
                None => {
                    return Ok(Self {
                        text: String::from_utf8_lossy(&bytes).into_owned(),
                        syntax_error: Some(format!("Unknown encoding name - {label}.")),
                        codec: SourceCodec::Utf8,
                    });
                }
            },
        };

        let decoded = match codec {
            SourceCodec::Utf8 => match String::from_utf8(bytes) {
                Ok(text) => Ok(text),
                Err(error) => Err((
                    String::from_utf8_lossy(error.as_bytes()).into_owned(),
                    "utf-8".to_string(),
                )),
            },
            SourceCodec::Ascii => {
                if bytes.iter().all(u8::is_ascii) {
                    Ok(String::from_utf8(bytes).expect("ASCII is UTF-8"))
                } else {
                    Err((
                        bytes.iter().map(|byte| char::from(*byte)).collect(),
                        "US-ASCII".to_string(),
                    ))
                }
            }
            SourceCodec::Binary => Ok(bytes.iter().map(|byte| char::from(*byte)).collect()),
            SourceCodec::Other(encoding) => {
                let (text, had_errors) = encoding.decode_without_bom_handling(&bytes);
                if had_errors {
                    Err((text.into_owned(), encoding.name().to_ascii_lowercase()))
                } else {
                    Ok(text.into_owned())
                }
            }
        };

        match decoded {
            Ok(text) => Ok(Self {
                text,
                syntax_error: None,
                codec,
            }),
            Err((text, encoding)) => Ok(Self {
                text,
                syntax_error: Some(format!("Invalid byte sequence in {encoding}.")),
                codec,
            }),
        }
    }

    pub(crate) fn encode<'a>(&self, source: &'a str) -> Result<Cow<'a, [u8]>> {
        match self.codec {
            SourceCodec::Utf8 => Ok(Cow::Borrowed(source.as_bytes())),
            SourceCodec::Ascii => {
                if source.is_ascii() {
                    Ok(Cow::Borrowed(source.as_bytes()))
                } else {
                    Err(Error::SourceEncoding {
                        encoding: "US-ASCII".to_string(),
                    })
                }
            }
            SourceCodec::Binary => {
                let mut bytes = Vec::with_capacity(source.len());
                for character in source.chars() {
                    let value = u32::from(character);
                    if value > u32::from(u8::MAX) {
                        return Err(Error::SourceEncoding {
                            encoding: "ASCII-8BIT".to_string(),
                        });
                    }
                    bytes.push(value as u8);
                }
                Ok(Cow::Owned(bytes))
            }
            SourceCodec::Other(encoding) => {
                let (bytes, _, had_errors) = encoding.encode(source);
                if had_errors {
                    Err(Error::SourceEncoding {
                        encoding: encoding.name().to_string(),
                    })
                } else {
                    Ok(bytes)
                }
            }
        }
    }

    pub(crate) fn map_offense_offsets(&self, offenses: &mut [Offense]) {
        if matches!(self.codec, SourceCodec::Utf8) {
            return;
        }
        for offense in offenses {
            let start = offense.location.start_byte.min(self.text.len());
            let end = offense.location.end_byte.min(self.text.len());
            if !self.text.is_char_boundary(start) || !self.text.is_char_boundary(end) {
                continue;
            }
            let Some(encoded_start) = self.encoded_len(&self.text[..start]) else {
                continue;
            };
            let Some(encoded_end) = self.encoded_len(&self.text[..end]) else {
                continue;
            };
            offense.location.start_byte = encoded_start;
            offense.location.end_byte = encoded_end;
        }
    }

    fn encoded_len(&self, source: &str) -> Option<usize> {
        match self.codec {
            SourceCodec::Utf8 => Some(source.len()),
            SourceCodec::Ascii => source.is_ascii().then_some(source.len()),
            SourceCodec::Binary => source
                .chars()
                .all(|character| u32::from(character) <= 255)
                .then(|| source.chars().count()),
            SourceCodec::Other(encoding) => {
                let (bytes, _, had_errors) = encoding.encode(source);
                (!had_errors).then_some(bytes.len())
            }
        }
    }
}

pub(crate) fn parser_source(source: &str) -> Cow<'_, str> {
    let Some(magic) = magic_encoding(source.as_bytes()) else {
        return Cow::Borrowed(source);
    };
    let Some(codec) = normalize_encoding(&magic.label) else {
        return Cow::Borrowed(source);
    };
    if matches!(codec, SourceCodec::Utf8) {
        return Cow::Borrowed(source);
    }

    let width = magic.end - magic.start;
    let alias = if width >= 5 { "utf-8" } else { "utf8" };
    if width < alias.len() {
        return Cow::Borrowed(source);
    }
    let mut replacement = alias.to_string();
    replacement.extend(std::iter::repeat_n(' ', width - alias.len()));
    let mut parser_source = source.to_string();
    parser_source.replace_range(magic.start..magic.end, &replacement);
    Cow::Owned(parser_source)
}

fn normalize_encoding(label: &str) -> Option<SourceCodec> {
    let normalized = label.trim().to_ascii_lowercase().replace('_', "-");
    match normalized.as_str() {
        "utf-8" | "utf8" | "utf8-mac" => Some(SourceCodec::Utf8),
        "us-ascii" | "ascii" => Some(SourceCodec::Ascii),
        "ascii-8bit" | "binary" => Some(SourceCodec::Binary),
        "windows-31j" | "cp932" | "sjis" => Some(SourceCodec::Other(SHIFT_JIS)),
        _ => Encoding::for_label(normalized.as_bytes()).map(SourceCodec::Other),
    }
}

fn magic_encoding(source: &[u8]) -> Option<MagicEncoding> {
    if source.starts_with(b"\xef\xbb\xbf") {
        return None;
    }
    static MAGIC_ENCODING: OnceLock<Regex> = OnceLock::new();
    let regex = MAGIC_ENCODING.get_or_init(|| {
        Regex::new(
            r"(?i)[\s#](?:en)?coding\s*[:=]\s*(utf8-mac|[a-z0-9_-]+?-(?:unix|dos|mac)|[a-z0-9_-]+)",
        )
        .expect("valid magic-encoding regex")
    });

    let mut lines = source.split(|byte| *byte == b'\n');
    let first = lines.next().unwrap_or_default();
    let (candidate, candidate_start) = if first.strip_prefix(b"#!").is_some() {
        (lines.next().unwrap_or_default(), first.len() + 1)
    } else {
        (first, 0)
    };
    if candidate.first() != Some(&b'#') {
        return None;
    }
    let candidate = String::from_utf8_lossy(candidate);
    let captures = regex.captures(&candidate)?;
    let value = captures.get(1)?;
    let raw_label = value.as_str();
    let lower_label = raw_label.to_ascii_lowercase();
    let suffix_len = ["-unix", "-dos", "-mac"]
        .into_iter()
        .find(|suffix| lower_label.ends_with(suffix))
        .map_or(0, str::len);
    let label = raw_label[..raw_label.len() - suffix_len].to_string();
    Some(MagicEncoding {
        label,
        start: candidate_start + value.start(),
        end: candidate_start + value.end(),
    })
}

#[cfg(test)]
mod tests {
    use super::SourceFile;

    #[test]
    fn detects_ruby_encoding_comment_forms() {
        for source in [
            b"# encoding: ASCII-8BIT\n\"\xff\"\n".as_slice(),
            b"# coding=ASCII-8BIT\n\"\xff\"\n".as_slice(),
            b"#!/usr/bin/env ruby\n# -*- coding: ASCII-8BIT -*-\n\"\xff\"\n".as_slice(),
            b"# coding: ASCII-8BIT-unix\n\"\xff\"\n".as_slice(),
        ] {
            let decoded = SourceFile::from_bytes(source.to_vec()).unwrap();
            assert!(decoded.syntax_error.is_none());
            assert_eq!(decoded.encode(&decoded.text).unwrap().as_ref(), source);
        }
        let vim =
            SourceFile::from_bytes(b"# vim:fileencoding=ASCII-8BIT\n\"\xff\"\n".to_vec()).unwrap();
        assert_eq!(
            vim.syntax_error.as_deref(),
            Some("Invalid byte sequence in utf-8.")
        );
        let bom = SourceFile::from_bytes(
            b"\xef\xbb\xbf# encoding: definitely-nope\nvalue = 1\n".to_vec(),
        )
        .unwrap();
        assert!(bom.syntax_error.is_none());
    }

    #[test]
    fn invalid_and_unknown_encoding_are_syntax_errors() {
        let invalid = SourceFile::from_bytes(b"\"\xff\"\n".to_vec()).unwrap();
        assert_eq!(
            invalid.syntax_error.as_deref(),
            Some("Invalid byte sequence in utf-8.")
        );
        let unknown =
            SourceFile::from_bytes(b"# encoding: not-real\nvalue = 1\n".to_vec()).unwrap();
        assert_eq!(
            unknown.syntax_error.as_deref(),
            Some("Unknown encoding name - not-real.")
        );
    }
}
