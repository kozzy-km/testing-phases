//! RForge's display face: [Epilogue](https://fonts.google.com/specimen/Epilogue)
//! (SIL OFL 1.1, `assets/fonts/Epilogue-OFL.txt`), registered by
//! [`rustudio_engine::ti::install`] as three families — the regular text weight, the
//! semibold used for headings and card titles, and the extrabold display
//! weight reserved for the one hero line and the success beat.
//!
//! Used by the Start Page and the loading screen; the Studio chrome keeps
//! Builder Sans until the user says otherwise.

/// Epilogue at its text weight (~460).
pub const REGULAR: &str = "epilogue";
/// Epilogue semibold (~680): headings, card titles, buttons.
pub const SEMIBOLD: &str = "epilogue-semibold";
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

/// Semibold shorthand (headings, card titles, button labels).
pub fn semibold(size: f32) -> egui::FontId {
    font(size, SEMIBOLD)
}

/// Extrabold shorthand (the hero display line).
pub fn extrabold(size: f32) -> egui::FontId {
    font(size, EXTRABOLD)
}
