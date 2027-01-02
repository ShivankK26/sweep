use std::fmt;

use serde::{Deserialize, Serialize};

/// How safe it is to remove something. Ordered from least to most protective,
/// so `max` of two tiers is always the more cautious one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum Tier {
    /// Verified, rebuildable and inactive. May be pre-selected.
    Safest = 1,
    /// Probably fine, but the user has to check something first.
    CheckFirst = 2,
    /// Personal or offline data. Review only, never selected in bulk.
    Personal = 3,
    /// Must stay: live databases, credentials, system files, unknown owner.
    Keep = 4,
}

impl Tier {
    pub const ALL: [Tier; 4] = [Tier::Safest, Tier::CheckFirst, Tier::Personal, Tier::Keep];

    pub fn number(self) -> u8 {
        self as u8
    }

    pub fn label(self) -> &'static str {
        match self {
            Tier::Safest => "Safest",
            Tier::CheckFirst => "Check first",
            Tier::Personal => "Personal (review only)",
            Tier::Keep => "Keep",
        }
    }

    /// Whether the UI may tick items of this tier before the user does.
    pub fn may_preselect(self) -> bool {
        self == Tier::Safest
    }

    /// Whether Undust may plan an action for this tier at all.
    pub fn is_actionable(self) -> bool {
        self <= Tier::CheckFirst
    }
}

impl fmt::Display for Tier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl From<Tier> for u8 {
    fn from(tier: Tier) -> u8 {
        tier.number()
    }
}

impl TryFrom<u8> for Tier {
    type Error = String;

    fn try_from(n: u8) -> Result<Self, String> {
        Tier::ALL
            .into_iter()
            .find(|tier| tier.number() == n)
            .ok_or_else(|| format!("tier must be 1, 2, 3 or 4, not {n}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_safest_tier_is_preselected_and_only_1_and_2_are_actionable() {
        let flags = Tier::ALL.map(|t| (t.number(), t.may_preselect(), t.is_actionable()));
        assert_eq!(
            flags,
            [(1, true, true), (2, false, true), (3, false, false), (4, false, false)]
        );
    }

    #[test]
    fn unknown_tiers_are_rejected() {
        for n in [0, 5, 255] {
            assert!(Tier::try_from(n).is_err());
        }
    }

    #[test]
    fn max_is_the_more_protective_tier() {
        assert_eq!(Tier::Safest.max(Tier::Keep), Tier::Keep);
    }
}
