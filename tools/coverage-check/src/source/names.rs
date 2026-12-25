//! Names of items, as an exception spells them.

use quote::ToTokens;
use syn::ItemImpl;

/// `Rectangle` for an inherent impl, `<Rectangle as HasArea>` for a trait's.
pub(super) fn of_impl(item: &ItemImpl) -> String {
    let own = compact(&item.self_ty);
    match &item.trait_ {
        Some((path, _)) => format!("<{own} as {}>", compact(path)),
        None => own,
    }
}

/// The tokens as one would write them: spaces only where words would touch,
/// and after commas.
pub(crate) fn compact(tokens: impl ToTokens) -> String {
    let spaced = tokens.to_token_stream().to_string();
    let mut name = String::new();
    for part in spaced.split_whitespace() {
        let touches_word = name.ends_with(is_word) && part.starts_with(is_word);
        if touches_word || name.ends_with(',') {
            name.push(' ');
        }
        name.push_str(part);
    }
    name
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '\'')
}
