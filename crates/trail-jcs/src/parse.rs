use crate::{Error, Number, Object, Value, canonicalize};

/// Parses `input` as one JSON text (RFC 8259) that is also I-JSON (RFC 7493).
pub(crate) const MAX_DEPTH: usize = 128;

/// Parses `input` like [`parse`] and requires it to be the canonical
/// serialization of the value it holds (storage spec 3.2).
pub fn parse_canonical(input: &[u8]) -> Result<Value, Error> {
    let value = parse(input)?;
    if canonicalize(&value) != input {
        return Err(Error::NotCanonical);
    }
    Ok(value)
}

pub fn parse(input: &[u8]) -> Result<Value, Error> {
    let text = std::str::from_utf8(input).map_err(|_| Error::InvalidUtf8)?;
    let mut parser = Parser {
        text,
        offset: 0,
        depth: 0,
    };
    parser.skip_white_space();
    let value = parser.value()?;
    parser.skip_white_space();
    if parser.offset != text.len() {
        return Err(parser.syntax("the end of the text"));
    }
    Ok(value)
}

struct Parser<'a> {
    text: &'a str,
    offset: usize,
    depth: usize,
}

impl Parser<'_> {
    fn syntax(&self, expected: &'static str) -> Error {
        Error::Syntax {
            offset: self.offset,
            expected,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.offset).copied()
    }

    fn skip_white_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.offset += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        if found {
            self.offset += 1;
        }
        found
    }

    fn expect(&mut self, byte: u8, expected: &'static str) -> Result<(), Error> {
        if self.eat(byte) {
            Ok(())
        } else {
            Err(self.syntax(expected))
        }
    }

    fn literal(&mut self, word: &str, value: Value) -> Result<Value, Error> {
        if self.text[self.offset..].starts_with(word) {
            self.offset += word.len();
            Ok(value)
        } else {
            Err(self.syntax("a value"))
        }
    }

    fn value(&mut self) -> Result<Value, Error> {
        match self.peek() {
            Some(b'n') => self.literal("null", Value::Null),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'"') => self.string().map(Value::String),
            Some(b'[') => self.array(),
            Some(b'{') => self.object(),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(self.syntax("a value")),
        }
    }

    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T, Error>) -> Result<T, Error> {
        if self.depth == MAX_DEPTH {
            return Err(Error::TooDeep);
        }
        self.depth += 1;
        let parsed = parse(self);
        self.depth -= 1;
        parsed
    }

    fn array(&mut self) -> Result<Value, Error> {
        self.offset += 1;
        self.nested(|parser| {
            let mut items = Vec::new();
            parser.skip_white_space();
            if parser.eat(b']') {
                return Ok(Value::Array(items));
            }
            loop {
                parser.skip_white_space();
                items.push(parser.value()?);
                parser.skip_white_space();
                if parser.eat(b']') {
                    return Ok(Value::Array(items));
                }
                parser.expect(b',', "',' or ']'")?;
            }
        })
    }

    fn object(&mut self) -> Result<Value, Error> {
        self.offset += 1;
        self.nested(|parser| {
            let mut members = Vec::new();
            parser.skip_white_space();
            if parser.eat(b'}') {
                return Ok(Value::Object(Object::new(members)?));
            }
            loop {
                parser.skip_white_space();
                if parser.peek() != Some(b'"') {
                    return Err(parser.syntax("a member name"));
                }
                let name = parser.string()?;
                parser.skip_white_space();
                parser.expect(b':', "':'")?;
                parser.skip_white_space();
                members.push((name, parser.value()?));
                parser.skip_white_space();
                if parser.eat(b'}') {
                    return Ok(Value::Object(Object::new(members)?));
                }
                parser.expect(b',', "',' or '}'")?;
            }
        })
    }

    fn number(&mut self) -> Result<Value, Error> {
        let start = self.offset;
        self.eat(b'-');
        match self.peek() {
            Some(b'0') => self.offset += 1,
            Some(b'1'..=b'9') => self.digits(),
            _ => return Err(self.syntax("a digit")),
        }
        if self.eat(b'.') {
            self.require_digits()?;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.offset += 1;
            if !self.eat(b'+') {
                self.eat(b'-');
            }
            self.require_digits()?;
        }
        let double: f64 = self.text[start..self.offset]
            .parse()
            .expect("the grammar admits only text that parses as a double");
        Number::new(double)
            .map(Value::Number)
            .ok_or(Error::NumberOutOfRange { offset: start })
    }

    fn digits(&mut self) {
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.offset += 1;
        }
    }

    fn require_digits(&mut self) -> Result<(), Error> {
        if !matches!(self.peek(), Some(b'0'..=b'9')) {
            return Err(self.syntax("a digit"));
        }
        self.digits();
        Ok(())
    }

    fn string(&mut self) -> Result<String, Error> {
        self.offset += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.text[self.offset..].chars().next() else {
                return Err(self.syntax("'\"'"));
            };
            self.offset += c.len_utf8();
            match c {
                '"' => return Ok(out),
                '\\' => out.push(self.escape()?),
                '\u{0}'..='\u{1f}' => {
                    self.offset -= 1;
                    return Err(self.syntax("an escaped control character"));
                }
                c => out.push(c),
            }
        }
    }

    fn escape(&mut self) -> Result<char, Error> {
        let Some(byte) = self.peek() else {
            return Err(self.syntax("an escape"));
        };
        self.offset += 1;
        Ok(match byte {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => self.unicode_escape()?,
            _ => {
                self.offset -= 1;
                return Err(self.syntax("an escape"));
            }
        })
    }

    fn unicode_escape(&mut self) -> Result<char, Error> {
        let escape_offset = self.offset - 2;
        let lone = Error::LoneSurrogate {
            offset: escape_offset,
        };
        let unit = self.hex4()?;
        match unit {
            0xd800..=0xdbff => {
                if !self.text[self.offset..].starts_with("\\u") {
                    return Err(lone);
                }
                self.offset += 2;
                let low = self.hex4()?;
                if !(0xdc00..=0xdfff).contains(&low) {
                    return Err(lone);
                }
                let scalar = 0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00);
                Ok(char::from_u32(scalar).expect("a surrogate pair encodes a scalar value"))
            }
            0xdc00..=0xdfff => Err(lone),
            scalar => Ok(char::from_u32(scalar).expect("a non-surrogate unit is a scalar value")),
        }
    }

    fn hex4(&mut self) -> Result<u32, Error> {
        let digits = self
            .text
            .get(self.offset..self.offset + 4)
            .ok_or_else(|| self.syntax("4 hexadecimal digits"))?;
        let unit = u32::from_str_radix(digits, 16)
            .ok()
            .filter(|_| digits.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| self.syntax("4 hexadecimal digits"))?;
        self.offset += 4;
        Ok(unit)
    }
}
