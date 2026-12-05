use gpui::Context;

use super::ReviewWindow;
use steelgum_platform::error_chain::ErrorChain;

impl ReviewWindow {
    pub(super) fn export_atom_preview(&mut self, cx: &mut Context<Self>) {
        let snapshot = match self.viewport.external_snapshot(&self.viewport_view()) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.status = Some(ErrorChain(error.as_ref()).to_string());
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
                view.status =
                    Some(result.unwrap_or_else(|error| ErrorChain(error.as_ref()).to_string()));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
