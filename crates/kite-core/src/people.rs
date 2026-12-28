//! How people appear: initials, a steady colour, and short lists of names.

use crate::mail::{addresses, Mail};
use crate::store::StoredMail;
use std::collections::HashSet;

const TONES: [&str; 6] = ["lilac", "sky", "mint", "butter", "rose", "peach"];

/// The same name always gets the same colour.
pub fn tone(name: &str) -> &'static str {
    TONES[name.encode_utf16().fold(0_u32, |sum, unit| sum.wrapping_mul(31).wrapping_add(unit.into())) as usize % TONES.len()]
}

/// Whether you wrote it. An address can be forged, but only the colour depends on this.
pub fn is_mine(mail: &Mail, me: &[String]) -> bool {
    mail.labels.iter().any(|l| l == "SENT") || me.contains(&mail.from_addr)
}

pub fn sender_tone(mail: &Mail, me: &[String]) -> &'static str {
    if is_mine(mail, me) { "peach" } else { tone(&mail.from_name) }
}

/// `Alex Morgan` becomes `AM`.
pub fn initials(name: &str) -> String {
    let firsts = name.split_whitespace().filter_map(|word| word.chars().find(|c| c.is_alphanumeric()));
    let initials: String = firsts.take(2).flat_map(char::to_uppercase).collect();
    if initials.is_empty() { "?".into() } else { initials }
}

/// `me, Maya, Priya +2`
pub fn recipients(to: &str, me: &[String]) -> String {
    let mut names: Vec<String> = vec![];
    for (name, addr) in addresses(to) {
        let short = if me.contains(&addr) {
            "me".into()
        } else if name == addr {
            addr.split('@').next().unwrap_or(&addr).to_string()
        } else if let Some((_, first)) = name.split_once(", ") {
            // "Lee, Ann" is written last name first.
            first.to_string()
        } else {
            name.split_whitespace().next().unwrap_or(&name).to_string()
        };
        if !names.contains(&short) {
            names.push(short);
        }
    }
    match names.len() {
        0 => "nobody".into(),
        n if n > 5 => format!("{} +{}", names[..4].join(", "), n - 4),
        _ => names.join(", "),
    }
}

/// Everyone who wrote or received any of these.
pub fn count(messages: &[StoredMail]) -> usize {
    let all = messages.iter().flat_map(|m| addresses(&m.mail.to).into_iter().map(|(_, addr)| addr).chain([m.mail.from_addr.clone()]));
    all.collect::<HashSet<_>>().len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_short() {
        let me = ["me@x.test".to_string()];
        assert_eq!(recipients("Me <me@x.test>, \"Lee, Ann\" <ann@x.test>, bob.r@x.test, Cy Young <cy@x.test>", &me), "me, Ann, bob.r, Cy");
        assert_eq!(recipients("a@x.test, b@x.test, c@x.test, d@x.test, e@x.test, f@x.test", &me), "a, b, c, d +2");
        assert_eq!((initials("Alex Morgan").as_str(), initials("'ann' (work) x").as_str(), initials("").as_str()), ("AM", "AW", "?"));
    }

    #[test]
    fn your_own_emails_are_peach() {
        let mail = Mail { from_name: "Zoom".into(), from_addr: "me@x.test".into(), ..Mail::default() };
        assert_eq!(sender_tone(&mail, &["me@x.test".into()]), "peach");
        assert_eq!(sender_tone(&mail, &[]), tone("Zoom"));
    }
}
