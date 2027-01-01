use thiserror::Error;

pub(crate) const TAG_INTEGER: u8 = 0x02;
pub(crate) const TAG_OCTET_STRING: u8 = 0x04;
pub(crate) const TAG_NULL: u8 = 0x05;
pub(crate) const TAG_OBJECT_IDENTIFIER: u8 = 0x06;
pub(crate) const TAG_SEQUENCE: u8 = 0x30;

const MAX_LENGTH_OCTETS: usize = 4;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub(crate) enum DerError {
    #[error("the encoding ends before the element is complete")]
    Truncated,
    #[error("the length of an element is not in the shortest definite form")]
    Length,
    #[error("an element has tag {found:#04x}, not {expected:#04x}")]
    Tag { expected: u8, found: u8 },
    #[error("a tag number above 30 is not accepted")]
    HighTagNumber,
    #[error("an integer is not in the shortest form, is negative or is too large")]
    Integer,
    #[error("bytes follow the last element")]
    Trailing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Element<'a> {
    pub tag: u8,
    pub value: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct DerReader<'a> {
    bytes: &'a [u8],
}

impl<'a> DerReader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self { DerReader { bytes } }

    pub(crate) fn is_empty(&self) -> bool { self.bytes.is_empty() }

    pub(crate) fn peek_tag(&self) -> Option<u8> { self.bytes.first().copied() }

    pub(crate) fn read(&mut self) -> Result<Element<'a>, DerError> {
        let (&tag, rest) = self.bytes.split_first().ok_or(DerError::Truncated)?;
        if tag & 0x1f == 0x1f {
            return Err(DerError::HighTagNumber);
        }
        let (&first, rest) = rest.split_first().ok_or(DerError::Truncated)?;
        let (length, rest) = if first < 0x80 {
            (first as usize, rest)
        } else {
            let octets = (first & 0x7f) as usize;
            if octets == 0 || octets > MAX_LENGTH_OCTETS {
                return Err(DerError::Length);
            }
            if rest.len() < octets {
                return Err(DerError::Truncated);
            }
            let (length_bytes, rest) = rest.split_at(octets);
            if length_bytes[0] == 0 {
                return Err(DerError::Length);
            }
            let length = length_bytes
                .iter()
                .fold(0usize, |length, byte| (length << 8) | *byte as usize);
            if length < 0x80 {
                return Err(DerError::Length);
            }
            (length, rest)
        };
        if rest.len() < length {
            return Err(DerError::Truncated);
        }
        let (value, rest) = rest.split_at(length);
        self.bytes = rest;
        Ok(Element { tag, value })
    }

    pub(crate) fn read_tag(&mut self, expected: u8) -> Result<&'a [u8], DerError> {
        let element = self.read()?;
        if element.tag != expected {
            return Err(DerError::Tag {
                expected,
                found: element.tag,
            });
        }
        Ok(element.value)
    }

    pub(crate) fn finish(&self) -> Result<(), DerError> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(DerError::Trailing)
        }
    }
}

pub(crate) fn small_unsigned(value: &[u8]) -> Result<u32, DerError> {
    let (&first, rest) = value.split_first().ok_or(DerError::Integer)?;
    if first & 0x80 != 0 {
        return Err(DerError::Integer);
    }
    let digits = if first == 0 {
        if let Some(next) = rest.first() {
            if next & 0x80 == 0 {
                return Err(DerError::Integer);
            }
        }
        rest
    } else {
        value
    };
    if digits.len() > 4 {
        return Err(DerError::Integer);
    }
    Ok(digits
        .iter()
        .fold(0u32, |number, byte| (number << 8) | *byte as u32))
}

pub(crate) fn element(tag: u8, value: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(value.len() + 6);
    bytes.push(tag);
    let length = value.len();
    if length < 0x80 {
        bytes.push(length as u8);
    } else {
        let length_bytes = (length as u64).to_be_bytes();
        let skip = length_bytes.iter().take_while(|byte| **byte == 0).count();
        bytes.push(0x80 | (length_bytes.len() - skip) as u8);
        bytes.extend_from_slice(&length_bytes[skip..]);
    }
    bytes.extend_from_slice(value);
    bytes
}

pub(crate) fn unsigned(value: u32) -> Vec<u8> {
    let digits = value.to_be_bytes();
    let skip = digits.iter().take_while(|byte| **byte == 0).count().min(3);
    let mut content = Vec::with_capacity(5);
    if digits[skip] & 0x80 != 0 {
        content.push(0);
    }
    content.extend_from_slice(&digits[skip..]);
    element(TAG_INTEGER, &content)
}

pub(crate) fn dotted(identifier: &[u8]) -> String {
    let mut arcs: Vec<u64> = Vec::new();
    let mut arc: u64 = 0;
    let mut complete = true;
    for byte in identifier {
        if arc > (u64::MAX >> 7) {
            return hex::encode(identifier);
        }
        arc = (arc << 7) | (byte & 0x7f) as u64;
        complete = byte & 0x80 == 0;
        if complete {
            if arcs.is_empty() {
                let first = (arc / 40).min(2);
                arcs.push(first);
                arcs.push(arc - first * 40);
            } else {
                arcs.push(arc);
            }
            arc = 0;
        }
    }
    if arcs.is_empty() || !complete {
        return hex::encode(identifier);
    }
    arcs.iter()
        .map(|arc| arc.to_string())
        .collect::<Vec<_>>()
        .join(".")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_element_is_written_and_read_with_short_and_long_lengths() {
        for length in [0usize, 1, 127, 128, 255, 256, 4896, 70000] {
            let value = vec![0xa5u8; length];
            let bytes = element(TAG_OCTET_STRING, &value);
            let mut reader = DerReader::new(&bytes);
            assert_eq!(reader.peek_tag(), Some(TAG_OCTET_STRING));
            assert_eq!(reader.read_tag(TAG_OCTET_STRING).unwrap(), value.as_slice());
            assert!(reader.is_empty());
            assert_eq!(reader.finish(), Ok(()));
        }
        assert_eq!(element(TAG_SEQUENCE, &[0u8; 127])[..2], [0x30, 0x7f]);
        assert_eq!(element(TAG_SEQUENCE, &[0u8; 128])[..3], [0x30, 0x81, 0x80]);
        assert_eq!(element(TAG_SEQUENCE, &[0u8; 256])[..4], [
            0x30, 0x82, 0x01, 0x00
        ]);
    }

    #[test]
    fn the_reader_refuses_lengths_that_are_not_in_the_shortest_definite_form() {
        let cases: [&[u8]; 5] = [
            &[0x04, 0x80],
            &[0x04, 0x81, 0x7f],
            &[0x04, 0x82, 0x00, 0x80],
            &[0x04, 0x85, 0x01, 0x00, 0x00, 0x00, 0x00],
            &[0x04, 0xff],
        ];
        for case in cases {
            assert_eq!(
                DerReader::new(case).read(),
                Err(DerError::Length),
                "{case:02x?}"
            );
        }
    }

    #[test]
    fn the_reader_refuses_truncated_elements_wrong_tags_and_trailing_bytes() {
        let cases: [&[u8]; 5] = [&[], &[0x04], &[0x04, 0x02, 0x01], &[0x04, 0x81], &[
            0x04, 0x82, 0x01,
        ]];
        for case in cases {
            assert_eq!(
                DerReader::new(case).read(),
                Err(DerError::Truncated),
                "{case:02x?}"
            );
        }
        assert_eq!(
            DerReader::new(&[0x04, 0x00]).read_tag(TAG_SEQUENCE),
            Err(DerError::Tag {
                expected: TAG_SEQUENCE,
                found: TAG_OCTET_STRING
            })
        );
        assert_eq!(
            DerReader::new(&[0x1f, 0x00]).read(),
            Err(DerError::HighTagNumber)
        );
        let mut reader = DerReader::new(&[0x05, 0x00, 0x00]);
        assert_eq!(reader.read_tag(TAG_NULL).unwrap(), &[] as &[u8]);
        assert_eq!(reader.finish(), Err(DerError::Trailing));
    }

    #[test]
    fn a_small_unsigned_integer_is_written_and_read() {
        for value in [
            0u32,
            1,
            127,
            128,
            255,
            256,
            2048,
            0x7fff_ffff,
            0x8000_0000,
            u32::MAX,
        ] {
            let bytes = unsigned(value);
            let mut reader = DerReader::new(&bytes);
            let content = reader.read_tag(TAG_INTEGER).unwrap();
            assert_eq!(small_unsigned(content), Ok(value), "{value}");
            assert!(reader.is_empty());
        }
        assert_eq!(unsigned(2048), vec![0x02, 0x02, 0x08, 0x00]);
        assert_eq!(unsigned(128), vec![0x02, 0x02, 0x00, 0x80]);
        let refused: [&[u8]; 5] = [&[], &[0x80], &[0x00, 0x01], &[0xff], &[
            0x01, 0x00, 0x00, 0x00, 0x00,
        ]];
        for case in refused {
            assert_eq!(small_unsigned(case), Err(DerError::Integer), "{case:02x?}");
        }
    }

    #[test]
    fn an_object_identifier_is_shown_in_dotted_form() {
        assert_eq!(
            dotted(&[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03, 0x13]),
            "2.16.840.1.101.3.4.3.19"
        );
        assert_eq!(
            dotted(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]),
            "1.2.840.10045.2.1"
        );
        assert_eq!(dotted(&[]), "");
        assert_eq!(dotted(&[0x2a, 0x86]), "2a86");
    }
}
