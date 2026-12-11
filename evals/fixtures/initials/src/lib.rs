//! The initials of a name.

/// The upper-case first letter of each word of `name`, in order.
#[must_use]
pub fn initials(name: &str) -> String {
    name.split(' ')
        .map(|word| word.chars().next().map_or(' ', |c| c.to_ascii_uppercase()))
        .collect()
}
