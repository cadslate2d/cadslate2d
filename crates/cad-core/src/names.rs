//! What the name of a table's row — a layer's, a linetype's, a group's —
//! may not be: held by the document, and by the intent IR, which refuses
//! such a name before anything runs (#613).

/// The longest name a row may have, in characters.
pub const MAX_NAME: usize = 255;

/// Characters a row's name may not contain.
pub const FORBIDDEN: &[char] = &[
    '<', '>', '/', '\\', '"', ':', ';', '?', '*', '|', '=', ',', '`',
];
