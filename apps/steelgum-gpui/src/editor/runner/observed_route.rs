//! Save a run's observed room transitions as a new route from the Playtests panel.

use gpui::Context;
use steelgum::playtest::ObservedRoute;

use super::ReviewWindow;
use steelgum_platform::error_chain::ErrorChain;

impl ReviewWindow {
    pub(super) fn save_observed_route(
        &mut self,
        route: Result<ObservedRoute, String>,
        cx: &mut Context<Self>,
    ) {
        if self.project_busy() || self.definitions.playtests.saving_observed {
            return;
        }
        let Some((root, _)) = self.project.source.as_ref() else {
            return;
        };
        let root = root.clone();
        let route = match route {
            Ok(route) => route,
            Err(error) => {
                self.definitions.playtests.observed_status = Some(Err(error));
                cx.notify();
                return;
            }
        };
        self.definitions.playtests.saving_observed = true;
        self.definitions.playtests.observed_status = None;
        cx.spawn(async move |entity, cx| {
            let worktree = root.clone();
            let saved = cx
                .background_executor()
                .spawn(async move { route.save(&worktree) })
                .await;
            let _ = entity.update(cx, |view, cx| {
                if view
                    .project
                    .source
                    .as_ref()
                    .is_none_or(|(source, _)| *source != root)
                {
                    return;
                }
                let tests = &mut view.definitions.playtests;
                tests.saving_observed = false;
                tests.observed_status = Some(
                    saved
                        .as_ref()
                        .cloned()
                        .map_err(|error| ErrorChain(error).to_string()),
                );
                if let Ok(route) = saved {
                    if !tests.routes.contains(&route) {
                        tests.routes.push(route.clone());
                        tests.routes.sort();
                    }
                    view.open_playtest_history(route, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
