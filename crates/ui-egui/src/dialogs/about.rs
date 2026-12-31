use super::Dialog;
use crate::controls::EditorUi as _;

/// Help ▸ About GridCraft: the app, its contributors and the AI models that helped. The credits
/// are compiled in (`crate::credits`, docs/contributors.md).
pub(super) fn about(ui: &mut egui::Ui, d: &mut Dialog) {
    ui.horizontal(|ui| {
        for tab in ["About", "Contributors", "Models"] {
            if ui.choice(d.tab == tab, tab).clicked() {
                d.tab = tab.to_string();
            }
        }
    });
    ui.rule();
    match d.tab.as_str() {
        "Contributors" => crate::credits::contributors_ui(ui),
        "Models" => crate::credits::models_ui(ui),
        _ => {
<<<<<<< Dexterity Sheets
            ui.heading(crate::channel::name());
            ui.label(format!("Version {}", gridcraft_collab::APP_VERSION.trim()));
            crate::dex_ui::releases::about_details(ui);
||||||| before
            ui.heading(crate::channel::name());
            ui.label(format!("Version {}", crate::channel::version()));
=======
            ui.caption(egui::RichText::new(crate::channel::name()).heading());
            ui.add(egui::Label::new(format!("Version {}", crate::channel::version())).selectable(true));
>>>>>>> official GridCraft
            if let Some(commit) = crate::channel::commit() {
                ui.add(egui::Label::new(egui::RichText::new(format!("Built from {commit}")).small()).selectable(true));
            }
            ui.add_space(4.0);
<<<<<<< Dexterity Sheets
            ui.label("Internal spreadsheet of Dexterity Design Services Pvt. Ltd.");
            ui.add_space(4.0);
            // Attribution required by the upstream licence (MIT OR Apache-2.0): keep it.
            ui.label("Based on GridCraft by the ArtCraft team (MIT/Apache-2.0).");
||||||| before
            ui.label("A clean-room, open-source, Rust-native spreadsheet. Part of ArtCraft.");
            ui.hyperlink_to("getartcraft.com/apps/gridcraft", "https://getartcraft.com/apps/gridcraft");
            ui.hyperlink_to("Join the ArtCraft Discord", "https://discord.gg/artcraft");
=======
            ui.caption("A clean-room, open-source, Rust-native spreadsheet. Part of ArtCraft.");
            ui.web_link("getartcraft.com/apps/gridcraft", "https://getartcraft.com/apps/gridcraft");
            ui.web_link("Join the ArtCraft Discord", "https://discord.gg/artcraft");
>>>>>>> official GridCraft
        }
    }
}
