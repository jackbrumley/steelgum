use gpui::Context;

use super::ReviewWindow;

impl ReviewWindow {
    pub(super) fn open_godot_preview(&mut self, cx: &mut Context<Self>) {
        self.project_controls.renderer_menu_index = None;
        let snapshot = match self.viewport.external_snapshot(&self.viewport_view()) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.status = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let (finished, result) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let result = crate::viewport::external::open_godot(snapshot);
            let _ = finished.send_blocking(result);
        });
        cx.spawn(async move |owner, cx| {
            if let Ok(Err(error)) = result.recv().await {
                let _ = owner.update(cx, |view, cx| {
                    view.status = Some(format!("{error:#}"));
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn export_atom_preview(&mut self, cx: &mut Context<Self>) {
        self.project_controls.renderer_menu_index = None;
        let snapshot = match self.viewport.external_snapshot(&self.viewport_view()) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.status = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let directory = self
            .project
            .source
            .as_ref()
            .map_or_else(std::env::temp_dir, |(root, _)| root.clone());
        let picker = cx.prompt_for_new_path(&directory, Some("steelgum-preview.glb"));
        cx.spawn(async move |owner, cx| {
            let result = match picker.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            snapshot
                                .export_o3de(&path)
                                .map(|()| format!("Exported {}", path.display()))
                        })
                        .await
                }
                Ok(Ok(None)) => return,
                Ok(Err(error)) => Err(error),
                Err(error) => Err(error.into()),
            };
            let _ = owner.update(cx, |view, cx| {
                view.status = Some(result.unwrap_or_else(|error| format!("{error:#}")));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
