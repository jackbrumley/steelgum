//! Rules-only playtests: the game's asset files are never read.
//!
//! The runner replaces the default asset source with one whose reads never
//! finish. A game's `AssetServer::load` calls still return handles, so its
//! systems run unchanged, but every handle stays loading: no model,
//! texture or sound is decoded, nothing touches the disk, and a project
//! copy without its assets logs no missing-path errors. Embedded assets,
//! such as the default font, have their own source and still load.
//!
//! A read that never finishes, rather than one that fails, is the point:
//! a failed load is an error the asset server logs, and these loads are
//! skipped by choice. The runner logs how many it skipped when the route
//! ends. A route whose rules need loaded asset data asks for `"mode":
//! "full"`.

use std::future::pending;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::asset::io::{
    AssetReader, AssetReaderError, AssetSourceBuilder, AssetSourceId, PathStream, VecReader,
};
use bevy::prelude::*;

/// How many asset files the game asked for and the run skipped.
#[derive(Clone, Default, Resource)]
pub(crate) struct SkippedAssets(Arc<AtomicUsize>);

impl SkippedAssets {
    pub(crate) fn count(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }
}

/// An asset reader whose reads never finish.
struct UnreadAssets {
    skipped: SkippedAssets,
}

impl AssetReader for UnreadAssets {
    async fn read<'a>(&'a self, _path: &'a Path) -> Result<VecReader, AssetReaderError> {
        self.skipped.0.fetch_add(1, Ordering::Relaxed);
        pending().await
    }

    async fn read_meta<'a>(&'a self, _path: &'a Path) -> Result<VecReader, AssetReaderError> {
        // A load reads its meta file first and stops here, so it counts once.
        self.skipped.0.fetch_add(1, Ordering::Relaxed);
        pending().await
    }

    async fn read_directory<'a>(
        &'a self,
        _path: &'a Path,
    ) -> Result<Box<PathStream>, AssetReaderError> {
        pending().await
    }

    async fn is_directory<'a>(&'a self, _path: &'a Path) -> Result<bool, AssetReaderError> {
        pending().await
    }
}

/// Register the unread source as the default. Call before the asset plugin.
pub(crate) fn plugin(app: &mut App) {
    let skipped = SkippedAssets::default();
    let reader = skipped.clone();
    app.register_asset_source(
        AssetSourceId::Default,
        AssetSourceBuilder::new(move || {
            Box::new(UnreadAssets {
                skipped: reader.clone(),
            })
        }),
    )
    .insert_resource(skipped);
}

#[cfg(test)]
mod tests {
    use bevy::app::ScheduleRunnerPlugin;
    use bevy::asset::AssetPlugin;
    use bevy::image::Image;

    use super::*;

    #[test]
    fn loads_stay_pending_and_are_counted_without_touching_the_disk() {
        let mut app = App::new();
        plugin(&mut app);
        app.add_plugins((
            MinimalPlugins.set(ScheduleRunnerPlugin::run_once()),
            AssetPlugin {
                file_path: "/this/folder/does/not/exist".into(),
                ..default()
            },
        ))
        .init_asset::<Image>();
        let handle: Handle<Image> = app
            .world()
            .resource::<AssetServer>()
            .load("textures/missing.png");
        // The read runs on the process-wide IO task pool, which the other
        // tests in this binary share. Under load (or coverage instrumentation)
        // it can start many frames late, so wait for it with a deadline
        // instead of a fixed frame count.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.world().resource::<SkippedAssets>().count() == 0
            && std::time::Instant::now() < deadline
        {
            app.update();
            bevy::tasks::tick_global_task_pools_on_main_thread();
            std::thread::yield_now();
        }
        let server = app.world().resource::<AssetServer>();
        assert!(!server.is_loaded_with_dependencies(&handle));
        assert!(server.load_state(&handle).is_loading());
        assert_eq!(app.world().resource::<SkippedAssets>().count(), 1);
    }
}
