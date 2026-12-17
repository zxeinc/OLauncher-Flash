//! Экраны приложения.

mod builds;
mod home;
mod mods;
mod profiles;
mod scene;
mod settings;

pub use builds::builds;
pub use home::home;
pub use mods::mods;
pub use profiles::{profiles, ProfileSection};
pub use settings::settings;

use crate::app::Message;
use crate::theme;
use eframe::egui::{self, Ui};

/// Показывает тост. Возвращает `true`, если пользователь закрыл его.
pub fn toast(ui: &mut Ui, message: &Message) -> bool {
    let color = if message.error {
        theme::colors().red
    } else {
        theme::colors().green
    };
    let mut closed = false;
    egui::Area::new(egui::Id::new("toast"))
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-26.0, 70.0))
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(theme::colors().surface_2)
                .stroke(egui::Stroke::new(1.0_f32, theme::colors().border))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(14, 10))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(80),
                })
                .show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter().circle_filled(rect.center(), 3.0, color);
                        ui.label(
                            egui::RichText::new(&message.text)
                                .font(theme::proportional(12.0))
                                .color(theme::colors().text),
                        );
                        if ui.small_button("×").clicked() {
                            closed = true;
                        }
                    });
                });
        });
    closed
}
