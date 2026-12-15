//! Whole-value pattern matcher implementing the Lattice setting pattern
//! dialect of ST-43 and bounds of ST-44 in
//! `docs/specs/app_sdk/07-settings.md`.

use crate::bounds::{MAX_PATTERN_BYTES, MAX_PATTERN_DEPTH};

#[derive(Clone, Debug)]
struct Class {
    negate: bool,
    ranges: Vec<(char, char)>,
    shorthands: Vec<Shorthand>,
}

#[derive(Clone, Copy, Debug)]
enum Shorthand {
    Digit,
    Word,
    Space,
}

#[derive(Clone, Debug)]
enum Node {
    Empty,
    Any,
    Literal(char),
    Class(Class),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Repeat {
        node: Box<Node>,
        min: usize,
        max: Option<usize>,
    },
}

/// Whether `pattern` uses only the ST-43 dialect.
pub(crate) fn is_valid(pattern: &str) -> bool {
    parse(pattern).is_ok()
}

/// Returns whether `value` matches the whole-value `pattern`.
///
/// Invalid patterns never match.
pub(crate) fn matches(pattern: &str, value: &str) -> bool {
    let Ok(node) = parse(pattern) else {
        return false;
    };
    let chars: Vec<char> = value.chars().collect();
    let mut positions = vec![false; chars.len() + 1];
    positions[0] = true;
    match_node(&node, &chars, &positions)[chars.len()]
}

struct Parser<'a> {
    chars: Vec<char>,
    pos: usize,
    _source: &'a str,
    depth: usize,
}

fn parse(pattern: &str) -> Result<Node, ()> {
    if pattern.len() > MAX_PATTERN_BYTES {
        return Err(());
    }
    let mut parser = Parser {
        chars: pattern.chars().collect(),
        pos: 0,
        _source: pattern,
        depth: 0,
    };
    if parser.peek() == Some('^') {
        parser.pos += 1;
    }
    let node = parser.parse_alt()?;
    if parser.peek() == Some('$') {
        parser.pos += 1;
    }
    if parser.pos != parser.chars.len() {
        return Err(());
    }
    Ok(node)
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn parse_alt(&mut self) -> Result<Node, ()> {
        let mut branches = vec![self.parse_seq()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_seq()?);
        }
        if branches.len() == 1 {
            Ok(branches.remove(0))
        } else {
            Ok(Node::Alt(branches))
        }
    }

    fn parse_seq(&mut self) -> Result<Node, ()> {
        let mut nodes = Vec::new();
        while let Some(ch) = self.peek() {
            if matches!(ch, ')' | '|' | '$') {
                break;
            }
            nodes.push(self.parse_piece()?);
        }
        match nodes.len() {
            0 => Ok(Node::Empty),
            1 => Ok(nodes.remove(0)),
            _ => Ok(Node::Seq(nodes)),
        }
    }

    fn parse_piece(&mut self) -> Result<Node, ()> {
        let atom = self.parse_atom()?;
        let repeat = match self.peek() {
            Some('*') => Some((0, None)),
            Some('+') => Some((1, None)),
            Some('?') => Some((0, Some(1))),
            _ => None,
        };
        let Some((min, max)) = repeat else {
            return Ok(atom);
        };
        self.pos += 1;
        if matches!(self.peek(), Some('*' | '+' | '?')) {
            return Err(());
        }
        Ok(Node::Repeat {
            node: Box::new(atom),
            min,
            max,
        })
    }

    fn parse_atom(&mut self) -> Result<Node, ()> {
        let Some(ch) = self.next() else {
            return Err(());
        };
        match ch {
            '.' => Ok(Node::Any),
            '(' => {
                if self.depth >= MAX_PATTERN_DEPTH {
                    return Err(());
                }
                self.depth += 1;
                let inner = self.parse_alt()?;
                if self.next() != Some(')') {
                    return Err(());
                }
                self.depth -= 1;
                Ok(inner)
            }
            '[' => self.parse_class(),
            '\\' => self.parse_escape(),
            '*' | '+' | '?' | ')' | ']' | '{' | '}' | '^' | '$' => Err(()),
            literal => Ok(Node::Literal(literal)),
        }
    }

    fn parse_escape(&mut self) -> Result<Node, ()> {
        let escaped = self.next().ok_or(())?;
        match escaped {
            'd' => Ok(Node::Class(Class {
                negate: false,
                ranges: Vec::new(),
                shorthands: vec![Shorthand::Digit],
            })),
            'w' => Ok(Node::Class(Class {
                negate: false,
                ranges: Vec::new(),
                shorthands: vec![Shorthand::Word],
            })),
            's' => Ok(Node::Class(Class {
                negate: false,
                ranges: Vec::new(),
                shorthands: vec![Shorthand::Space],
            })),
            '\\' | '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '|' | '^' | '$' | '-' => {
                Ok(Node::Literal(escaped))
            }
            _ => Err(()),
        }
    }

    fn parse_class(&mut self) -> Result<Node, ()> {
        let negate = self.peek() == Some('^');
        if negate {
            self.pos += 1;
        }
        let mut ranges = Vec::new();
        let mut shorthands = Vec::new();
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if ch == ']' {
                self.pos += 1;
                if self.pos == start + 1 {
                    return Err(());
                }
                return Ok(Node::Class(Class {
                    negate,
                    ranges,
                    shorthands,
                }));
            }
            parse_class_item(self, &mut ranges, &mut shorthands)?;
        }
        Err(())
    }
}

fn parse_class_item(
    parser: &mut Parser<'_>,
    ranges: &mut Vec<(char, char)>,
    shorthands: &mut Vec<Shorthand>,
) -> Result<(), ()> {
    let Some(start) = parse_class_char(parser, shorthands)? else {
        return Ok(());
    };
    if parser.peek() == Some('-') && parser.chars.get(parser.pos + 1) != Some(&']') {
        parser.pos += 1;
        let end = parse_class_char(parser, shorthands)?.ok_or(())?;
        if start > end {
            return Err(());
        }
        ranges.push((start, end));
    } else {
        ranges.push((start, start));
    }
    Ok(())
}

fn parse_class_char(
    parser: &mut Parser<'_>,
    shorthands: &mut Vec<Shorthand>,
) -> Result<Option<char>, ()> {
    let ch = parser.next().ok_or(())?;
    if ch != '\\' {
        return Ok(Some(ch));
    }
    let escaped = parser.next().ok_or(())?;
    let shorthand = match escaped {
        'd' => Some(Shorthand::Digit),
        'w' => Some(Shorthand::Word),
        's' => Some(Shorthand::Space),
        _ => None,
    };
    if let Some(shorthand) = shorthand {
        shorthands.push(shorthand);
        return Ok(None);
    }
    if matches!(
        escaped,
        '\\' | '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '|' | '^' | '$' | '-'
    ) {
        Ok(Some(escaped))
    } else {
        Err(())
    }
}

fn match_node(node: &Node, chars: &[char], positions: &[bool]) -> Vec<bool> {
    match node {
        Node::Empty => positions.to_vec(),
        Node::Any | Node::Literal(_) | Node::Class(_) => step(node, chars, positions),
        Node::Seq(nodes) => {
            let mut current = positions.to_vec();
            for node in nodes {
                current = match_node(node, chars, &current);
                if !current.iter().any(|active| *active) {
                    break;
                }
            }
            current
        }
        Node::Alt(branches) => {
            let mut result = vec![false; positions.len()];
            for branch in branches {
                union_into(&mut result, &match_node(branch, chars, positions));
            }
            result
        }
        Node::Repeat { node, min, max } => match_repeat(node, *min, *max, chars, positions),
    }
}

fn match_repeat(
    node: &Node,
    min: usize,
    max: Option<usize>,
    chars: &[char],
    positions: &[bool],
) -> Vec<bool> {
    let mut result = vec![false; positions.len()];
    let mut current = positions.to_vec();
    let mut count = 0_usize;
    if min == 0 {
        union_into(&mut result, &current);
    }
    while count < min {
        current = match_node(node, chars, &current);
        if !current.iter().any(|active| *active) {
            return result;
        }
        count += 1;
    }
    union_into(&mut result, &current);
    let limit = max.unwrap_or(chars.len() + 1);
    let mut seen: Vec<Vec<bool>> = Vec::new();
    while count < limit {
        if seen.contains(&current) {
            break;
        }
        seen.push(current.clone());
        let next = match_node(node, chars, &current);
        if !next.iter().any(|active| *active) {
            break;
        }
        union_into(&mut result, &next);
        current = next;
        count += 1;
    }
    result
}

fn step(node: &Node, chars: &[char], positions: &[bool]) -> Vec<bool> {
    let mut next = vec![false; positions.len()];
    for (index, active) in positions.iter().enumerate() {
        if !active || index == chars.len() {
            continue;
        }
        if atom_matches(node, chars[index]) {
            next[index + 1] = true;
        }
    }
    next
}

fn atom_matches(node: &Node, ch: char) -> bool {
    match node {
        Node::Any => true,
        Node::Literal(literal) => *literal == ch,
        Node::Class(class) => class_matches(class, ch),
        _ => false,
    }
}

fn class_matches(class: &Class, ch: char) -> bool {
    let mut hit = class
        .ranges
        .iter()
        .any(|&(low, high)| ch >= low && ch <= high);
    for shorthand in &class.shorthands {
        hit |= shorthand_matches(*shorthand, ch);
    }
    hit != class.negate
}

fn shorthand_matches(shorthand: Shorthand, ch: char) -> bool {
    match shorthand {
        Shorthand::Digit => ch.is_ascii_digit(),
        Shorthand::Word => ch.is_ascii_alphanumeric() || ch == '_',
        Shorthand::Space => ch.is_whitespace(),
    }
}

fn union_into(target: &mut [bool], source: &[bool]) {
    for (slot, value) in target.iter_mut().zip(source) {
        *slot |= *value;
    }
}
