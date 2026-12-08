//! RForge's display face: [Epilogue](https://fonts.google.com/specimen/Epilogue)
//! (SIL OFL 1.1, `assets/fonts/Epilogue-OFL.txt`), registered by
//! [`rustudio_engine::ti::install`] as one family per weight — the regular
//! text weight, medium for secondary copy, the semibold used for headings and
//! card titles, bold for buttons and the strongest labels, and the extrabold
//! display weight reserved for hero lines and the success beat.
//!
//! Used by the Start Page and the loading screen; the Studio chrome keeps
//! Builder Sans until the user says otherwise.

/// Epilogue at its text weight (~460).
pub const REGULAR: &str = "epilogue";
/// Epilogue medium (~540): secondary copy and quiet labels.
pub const MEDIUM: &str = "epilogue-medium";
/// Epilogue semibold (~680): headings, card titles.
pub const SEMIBOLD: &str = "epilogue-semibold";
/// Epilogue bold (~760): buttons, toggles, and the strongest labels.
pub const BOLD: &str = "epilogue-bold";
/// Epilogue extrabold (~830): the hero display line.
pub const EXTRABOLD: &str = "epilogue-extrabold";

/// The FontId for a display face at `size`.
pub fn font(size: f32, family: &str) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(family.into()))
}

/// Text-face shorthand.
pub fn regular(size: f32) -> egui::FontId {
    font(size, REGULAR)
}

/// Medium shorthand (secondary copy, chat bubbles).
pub fn medium(size: f32) -> egui::FontId {
    font(size, MEDIUM)
}

/// Semibold shorthand (headings, card titles).
pub fn semibold(size: f32) -> egui::FontId {
    font(size, SEMIBOLD)
}

/// Bold shorthand (buttons, toggles, strong labels).
pub fn bold(size: f32) -> egui::FontId {
    font(size, BOLD)
}

/// Extrabold shorthand (the hero display line).
pub fn extrabold(size: f32) -> egui::FontId {
    font(size, EXTRABOLD)
}
