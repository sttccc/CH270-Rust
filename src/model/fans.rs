//! Case fans only. The CPU cooler, graphics card and power supply own their fans.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(usize)]
pub enum FanSlot {
    TopLeft,
    TopRight,
    SideUpper,
    SideLower,
    Bottom,
    // The original five tachometer indices also occur in saved settings.
    SideMiddle,
}

impl FanSlot {
    pub const TOP: [Self; 2] = [Self::TopLeft, Self::TopRight];
    pub const SIDE: [Self; 3] = [Self::SideUpper, Self::SideMiddle, Self::SideLower];
    pub const ORDER: [Self; 6] = [
        Self::TopLeft,
        Self::TopRight,
        Self::SideUpper,
        Self::SideMiddle,
        Self::SideLower,
        Self::Bottom,
    ];
    pub const fn name(self) -> &'static str {
        match self {
            Self::TopLeft => "顶部左",
            Self::TopRight => "顶部右",
            Self::SideUpper => "侧面上",
            Self::SideMiddle => "侧面中",
            Self::SideLower => "侧面下",
            Self::Bottom => "底部",
        }
    }
    pub fn is_side(self) -> bool {
        Self::SIDE.contains(&self)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SideSize {
    #[default]
    Mm120,
    Mm140,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanSpec {
    pub installed: bool,
    pub reverse_blade: bool,
    /// False means that the open face looks into the case.
    pub flipped: bool,
}

impl FanSpec {
    pub fn intake(self) -> bool {
        self.reverse_blade != self.flipped
    }
    pub fn flow(self) -> &'static str {
        if self.intake() { "进风" } else { "排风" }
    }
    pub fn blade(self) -> &'static str {
        if self.reverse_blade {
            "反叶"
        } else {
            "正叶"
        }
    }
    pub fn mount(self) -> &'static str {
        if self.flipped { "反装" } else { "正装" }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FanLayout {
    pub side: SideSize,
    pub positions: [FanSpec; 6],
}

impl Default for FanLayout {
    fn default() -> Self {
        let exhaust = FanSpec {
            installed: true,
            reverse_blade: false,
            flipped: false,
        };
        let intake = FanSpec {
            reverse_blade: true,
            ..exhaust
        };
        let bottom = FanSpec {
            flipped: true,
            ..exhaust
        };
        Self {
            side: SideSize::Mm120,
            positions: [
                exhaust,
                exhaust,
                intake,
                intake,
                bottom,
                FanSpec {
                    installed: false,
                    ..intake
                },
            ],
        }
    }
}

impl FanLayout {
    pub(crate) const MACH120_THICKNESS: u16 = 30;

    pub fn fits(&self, slot: FanSlot) -> bool {
        slot != FanSlot::SideMiddle || self.side == SideSize::Mm120
    }
    pub fn installed(&self, slot: FanSlot) -> bool {
        self.fits(slot) && self.positions[slot as usize].installed
    }
    pub fn diameter(&self, slot: FanSlot) -> u16 {
        if slot.is_side() && self.side == SideSize::Mm140 {
            140
        } else {
            120
        }
    }
    /// Case fan frame depth in millimetres. Only the optional 140 mm
    /// side frames retain the standard 25 mm profile.
    pub fn thickness(&self, slot: FanSlot) -> u16 {
        if self.diameter(slot) == 140 {
            25
        } else {
            Self::MACH120_THICKNESS
        }
    }
    pub fn count(&self) -> usize {
        FanSlot::ORDER
            .into_iter()
            .filter(|&s| self.installed(s))
            .count()
    }
}
