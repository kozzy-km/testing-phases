//! The Studio top row's right-hand cluster: File Sync, Ruppy, Collaborate,
//! the sharing actions (notifications and the account live in the document header).
//!
//! ## Why this module exists
//!
//! The cluster used to be a fixed row of buttons — two of them text pills whose
//! width depended on the language — and the ribbon tabs reserved a hard-coded
//! 360 points for it. The real row was wider than that, so at a narrow width or
//! a high interface scale the tabs and the cluster drew over each other.
//!
//! Now every action is one icon of a fixed size, and the cluster is *planned*
//! before anything is positioned: [`fit`] takes the points actually left over
//! and decides how many icons stay out and how many fold into an overflow menu.
//! The tabs are then laid out against the plan's real width, so the two can
//! never overlap.
//!
//! ## Why points, not pixels
//!
//! egui works in points, and `pixels_per_point` already carries both the
//! display's DPI and the user's interface scale. Measuring the leftover width in
//! points therefore adapts to a 3× phone and a 200% desktop scale by the same
//! arithmetic — there is no separate DPI branch to get out of sync.
//!
//! The planning is pure arithmetic with no egui state, so the widths are unit
//! tested directly rather than eyeballed on a device.

/// One icon button's width.
pub const ICON_W: f32 = 32.0;
/// The gap between two buttons (also the layout's item spacing).
pub const GAP: f32 = 4.0;
/// The account avatar is round and slightly smaller than an action button.
pub const AVATAR_W: f32 = 34.0;
/// What one more action costs, gap included.
pub const UNIT: f32 = ICON_W + GAP;
/// Breathing room between the ribbon tabs and the cluster.
pub const EDGE: f32 = 10.0;

/// The actions, **least important first**: the overflow menu takes them from the
/// front, so the connection tools (File Sync, Ruppy) are the last to fold away and
/// the account never folds at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopAction {
    Notifications,
    ShareLink,
    SendToPc,
    ShareFile,
    Collaborate,
    Ruppy,
    FileSync,
}

/// Display order, left to right, with the account after the last one.
pub const ORDER: [TopAction; 7] = [
    TopAction::Notifications,
    TopAction::ShareLink,
    TopAction::SendToPc,
    TopAction::ShareFile,
    TopAction::Collaborate,
    TopAction::Ruppy,
    TopAction::FileSync,
];

impl TopAction {
    /// The glyph name. `ruppy` paints the brand art untinted; the rest are
    /// in the bundled set (there is a test).
    pub fn icon(self) -> &'static str {
        match self {
            TopAction::Notifications => "bell",
            TopAction::ShareLink => "share",
            TopAction::SendToPc => "qrcode",
            TopAction::ShareFile => "device-floppy",
            TopAction::Collaborate => "users-group",
            TopAction::Ruppy => "ruppy",
            TopAction::FileSync => "refresh-dot",
        }
    }

    /// The English string the overflow menu shows, already a translation key.
    pub fn label(self) -> &'static str {
        match self {
            TopAction::Notifications => "Notifications",
            TopAction::ShareLink => "Copy experience link",
            TopAction::SendToPc => "Send to PC (QR)",
            TopAction::ShareFile => "Share file…",
            TopAction::Collaborate => "Collaborate",
            TopAction::Ruppy => "Ruppy AI",
            TopAction::FileSync => "File Sync",
        }
    }
}

/// One action as it stands this frame: its tooltip, its status dot and the
/// count it wants to show. Built by the editor, drawn by the top row.
#[derive(Clone, Debug)]
pub struct Item {
    pub action: TopAction,
    pub tip: String,
    /// A small status dot in the corner (File Sync).
    pub dot: Option<egui::Color32>,
    /// A count badge; 0 means none.
    pub badge: usize,
    pub enabled: bool,
}

impl Item {
    pub fn new(action: TopAction, tip: impl Into<String>) -> Self {
        Self { action, tip: tip.into(), dot: None, badge: 0, enabled: true }
    }
}

/// How the cluster fits in the width it was given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// How many of [`ORDER`]'s trailing actions stay on the bar.
    pub visible: usize,
    /// Whether an overflow button is needed for the rest.
    pub overflow: bool,
    /// The exact width the cluster will occupy, gaps included.
    pub width: f32,
}

impl Fit {
    /// The first index of [`ORDER`] that stays on the bar.
    pub fn start(&self, n: usize) -> usize {
        n.saturating_sub(self.visible)
    }
}

/// The width of the cluster with every action on the bar and no overflow.
pub fn all_width(n: usize) -> f32 {
    if n == 0 { 0.0 } else { n as f32 * UNIT - GAP }
}

/// Plan the cluster for `budget` points and `n` actions.
///
/// Folding a single action into a menu saves nothing — the menu button costs
/// exactly what the action did — so the plan never keeps `n - 1` actions out:
/// it either shows all of them, or folds at least two.
pub fn fit(budget: f32, n: usize) -> Fit {
    if n == 0 {
        return Fit { visible: 0, overflow: false, width: 0.0 };
    }
    let full = all_width(n);
    if budget >= full {
        return Fit { visible: n, overflow: false, width: full };
    }
    // The account and notifications live in the document header; the floor
    // here is just the command group's overflow button.
    let base = ICON_W;
    let room = ((budget - base) / UNIT).floor().max(0.0) as usize;
    let visible = room.min(n.saturating_sub(2));
    Fit { visible, overflow: true, width: base + visible as f32 * UNIT }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_shows_when_it_fits() {
        let f = fit(all_width(ORDER.len()) + 40.0, ORDER.len());
        assert!(!f.overflow);
        assert_eq!(f.visible, ORDER.len());
        assert_eq!(f.start(ORDER.len()), 0);
    }

    #[test]
    fn folding_actually_saves_width() {
        let n = ORDER.len();
        // One point short of the full row: the plan must get *smaller*, not
        // swap one action for an equally wide menu button.
        let f = fit(all_width(n) - 1.0, n);
        assert!(f.overflow);
        assert!(f.width < all_width(n), "{} !< {}", f.width, all_width(n));
        assert!(f.visible <= n - 2);
    }

    #[test]
    fn the_plan_never_overflows_a_budget_it_can_meet() {
        let n = ORDER.len();
        let floor = ICON_W;
        for whole in 0..900 {
            let budget = whole as f32;
            let f = fit(budget, n);
            if budget >= floor {
                assert!(f.width <= budget, "budget {budget} -> width {}", f.width);
            } else {
                // Below the floor nothing more can be folded; the row itself is
                // narrower than any device, and the tabs are clipped instead.
                assert_eq!(f.visible, 0);
                assert!(f.overflow);
            }
        }
    }

    #[test]
    fn a_narrow_high_dpi_row_keeps_the_action_menu() {
        // A 5-inch phone at 3x with the interface scale up: ~150 points left.
        let f = fit(150.0, ORDER.len());
        assert!(f.overflow);
        assert!(f.width <= 150.0);
        assert!(f.width >= ICON_W);
    }

    #[test]
    fn the_most_important_actions_are_the_last_to_fold() {
        let f = fit(all_width(ORDER.len()) - UNIT * 3.0, ORDER.len());
        let kept = &ORDER[f.start(ORDER.len())..];
        assert!(kept.contains(&TopAction::FileSync));
        assert!(kept.contains(&TopAction::Ruppy));
        assert!(!kept.contains(&TopAction::Notifications));
    }

    #[test]
    fn no_actions_means_no_command_group() {
        let f = fit(10.0, 0);
        assert_eq!(f.visible, 0);
        assert!(!f.overflow);
        assert_eq!(f.width, 0.0);
    }

    #[test]
    fn every_cluster_icon_exists() {
        for a in ORDER {
            assert!(crate::plush::has(a.icon()), "missing icon: {}", a.icon());
        }
    }
}
