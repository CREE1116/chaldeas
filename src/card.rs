//! Port of app/battle/models/command_card.dart.
use crate::enums::CommandCardAttackType;
use crate::gamedata::*;
use crate::vals::DataVals;

pub const ARTS: i64 = 1;
pub const BUSTER: i64 = 2;
pub const QUICK: i64 = 3;
pub const EXTRA: i64 = 4;
pub const BLANK: i64 = 5;
pub const WEAK: i64 = 10;
pub const STRENGTH: i64 = 11;
const CRITICAL_HIT: i64 = 4100;

pub fn is_arts(c: i64) -> bool {
    c == ARTS
}
pub fn is_buster(c: i64) -> bool {
    c == BUSTER || c == 60
}
pub fn is_quick(c: i64) -> bool {
    c == QUICK
}
pub fn is_extra(c: i64) -> bool {
    c == EXTRA || c == 104
}

/// `BattleChainType`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Chain {
    #[default]
    None,
    Arts,
    Buster,
    Quick,
    Brave,
    BraveArts,
    BraveBuster,
    BraveQuick,
    Mighty,
    BraveMighty,
    Error,
}

impl Chain {
    pub fn is_valid(self) -> bool {
        self != Chain::None && self != Chain::Error
    }
    pub fn is_arts(self) -> bool {
        matches!(self, Chain::Arts | Chain::BraveArts)
    }
    pub fn is_buster(self) -> bool {
        matches!(self, Chain::Buster | Chain::BraveBuster)
    }
    pub fn is_quick(self) -> bool {
        matches!(self, Chain::Quick | Chain::BraveQuick)
    }
    pub fn is_same_color(self) -> bool {
        self.is_arts() || self.is_buster() || self.is_quick()
    }
    pub fn is_brave(self) -> bool {
        matches!(self, Chain::Brave | Chain::BraveArts | Chain::BraveBuster | Chain::BraveQuick | Chain::BraveMighty)
    }
    pub fn is_mighty(self) -> bool {
        matches!(self, Chain::Mighty | Chain::BraveMighty)
    }
    fn individuality(self) -> impl Iterator<Item = i64> {
        let c = &game().consts;
        [
            (self.is_arts(), c.artsChainIndividuality),
            (self.is_buster(), c.busterChainIndividuality),
            (self.is_quick(), c.quickChainIndividuality),
            (self.is_brave(), c.braveChainIndividuality),
            (self.is_mighty(), c.mightyChainIndividuality),
            (self == Chain::Error, c.chainErrorIndividuality),
        ]
        .into_iter()
        .filter_map(|(on, t)| on.then_some(t))
    }
    pub fn from_basic(arts: bool, buster: bool, quick: bool, mighty: bool, brave: bool) -> Chain {
        let pick = |b, n| if brave { b } else { n };
        if mighty {
            pick(Chain::BraveMighty, Chain::Mighty)
        } else if arts {
            pick(Chain::BraveArts, Chain::Arts)
        } else if buster {
            pick(Chain::BraveBuster, Chain::Buster)
        } else if quick {
            pick(Chain::BraveQuick, Chain::Quick)
        } else {
            pick(Chain::Brave, Chain::None)
        }
    }
}

/// `CommandCardData`
#[derive(Clone, Debug)]
pub struct Card {
    pub cardType: i64,
    /// `cardDetail.hitsDistribution`
    pub hits: &'static [i64],
    pub attackType: CommandCardAttackType,
    /// The rest of `cardDetail`; NP cards have none.
    pub detail: Option<&'static CardDetail>,
    pub cardIndex: i64,
    pub cardStrengthen: i64,
    pub npGain: i64,
    pub base_traits: Vec<i64>,
    pub isTD: bool,
    pub critical: bool,
    pub td: Option<&'static Td>,
    pub counterVals: Option<&'static DataVals>,
    pub chainType: Chain,
}

impl Card {
    pub fn traits(&self) -> Vec<i64> {
        let mut r = self.base_traits.clone();
        if self.critical {
            r.push(CRITICAL_HIT);
        }
        r.extend(self.chainType.individuality());
        r
    }
    pub fn is_all(&self) -> bool {
        self.attackType == CommandCardAttackType::all
    }
}

/// `CombatAction`
#[derive(Clone, Debug)]
pub struct CombatAction {
    pub actor: usize,
    pub card: Card,
}
