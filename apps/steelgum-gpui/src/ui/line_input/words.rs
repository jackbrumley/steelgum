use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Space,
    Word,
    Symbol,
}

fn kind(character: char) -> Kind {
    if character.is_whitespace() {
        Kind::Space
    } else if character.is_alphanumeric() || character == '_' {
        Kind::Word
    } else {
        Kind::Symbol
    }
}

pub(super) fn at(text: &str, index: usize) -> Range<usize> {
    let index = if index == text.len() {
        text.char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    } else {
        index
    };
    let Some(character) = text[index..].chars().next() else {
        return index..index;
    };
    let selected = kind(character);
    let start = text[..index]
        .char_indices()
        .rev()
        .take_while(|(_, character)| kind(*character) == selected)
        .last()
        .map_or(index, |(index, _)| index);
    let end = text[index..]
        .char_indices()
        .find(|(_, character)| kind(*character) != selected)
        .map_or(text.len(), |(offset, _)| index + offset);
    start..end
}

pub(super) fn previous(text: &str, caret: usize) -> usize {
    text[..caret]
        .char_indices()
        .rev()
        .find(|(_, character)| !character.is_whitespace())
        .map_or(0, |(index, _)| at(text, index).start)
}

pub(super) fn next(text: &str, caret: usize) -> usize {
    if caret >= text.len() {
        return text.len();
    }
    let end = at(text, caret).end;
    text[end..]
        .char_indices()
        .find(|(_, character)| !character.is_whitespace())
        .map_or(text.len(), |(offset, _)| end + offset)
}
