use eframe::egui;
use egui_toast::{Toast, ToastKind, ToastOptions, Toasts};

/// Toast notification helper for MAMEUIx.
pub struct NotificationManager {
    toasts: Toasts,
}

impl NotificationManager {
    pub fn new() -> Self {
        Self {
            toasts: Toasts::new()
                .anchor(egui::Align2::RIGHT_TOP, (-16.0, 16.0))
                .direction(egui::Direction::TopDown),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        self.toasts.show(ctx);
    }

    pub fn info(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.push(ToastKind::Info, title, message, 3.0);
    }

    pub fn success(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.push(ToastKind::Success, title, message, 3.5);
    }

    pub fn warning(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.push(ToastKind::Warning, title, message, 4.0);
    }

    pub fn error(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.push(ToastKind::Error, title, message, 5.0);
    }

    /// An error whose explanation the user needs time to read, such as MAME's
    /// own message for a failed launch.
    pub fn error_detailed(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.push(ToastKind::Error, title, message, 12.0);
    }

    fn push(
        &mut self,
        kind: ToastKind,
        title: impl Into<String>,
        message: impl Into<String>,
        seconds: f64,
    ) {
        let text = format!("{}\n{}", title.into(), message.into());
        let options = ToastOptions::default()
            .duration_in_seconds(seconds)
            .show_progress(true);
        self.toasts.add(Toast {
            kind,
            text: text.into(),
            options,
            ..Default::default()
        });
    }
}

impl Default for NotificationManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toasts_anchor_inside_top_right_and_stack_downward() {
        let mut manager = NotificationManager::new();
        manager.info("First", "First toast message");
        manager.success("Second", "Second toast message");

        let ctx = egui::Context::default();
        let screen_rect =
            egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 720.0));
        let mut output = egui::FullOutput::default();
        for _ in 0..2 {
            let raw_input = egui::RawInput {
                screen_rect: Some(screen_rect),
                ..Default::default()
            };
            output = ctx.run(raw_input, |ctx| {
                manager.show(ctx);
            });
        }

        let mut toast_boxes: Vec<egui::Rect> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Rect(rect_shape)
                    if rect_shape.rect.width() > 80.0 && rect_shape.rect.height() > 20.0 =>
                {
                    Some(rect_shape.rect)
                }
                _ => None,
            })
            .collect();

        // Deduplicate identical rects from layered borders/backgrounds
        toast_boxes.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
        let mut unique_y_centers: Vec<f32> = Vec::new();
        for rect in &toast_boxes {
            assert!(
                rect.max.x <= screen_rect.max.x,
                "Toast exceeded right viewport edge: {:?} vs {:?}",
                rect,
                screen_rect
            );
            assert!(
                rect.min.x >= screen_rect.max.x * 0.5,
                "Toast should be anchored on the right side: {:?}",
                rect
            );
            assert!(
                rect.min.y >= 15.0,
                "Toast should not stack upward above top margin: {:?}",
                rect
            );
            let yc = rect.center().y;
            if unique_y_centers
                .last()
                .is_none_or(|prev| (yc - *prev).abs() > 10.0)
            {
                unique_y_centers.push(yc);
            }
        }

        assert!(
            unique_y_centers.len() >= 2,
            "Expected at least 2 distinct stacked toast rows, got {:?}",
            toast_boxes
        );
        assert!(
            unique_y_centers[1] > unique_y_centers[0],
            "Second toast should stack downward: {:?}",
            unique_y_centers
        );
    }
}
