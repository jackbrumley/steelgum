//! The registry's own rules: IDs, explanations and both systems covered.

use super::*;

#[test]
fn entries_follow_their_ids() {
    for dependency in &REGISTRY {
        assert_eq!(entry(dependency.id).id, dependency.id);
        assert_eq!(
            DependencyId::parse(dependency.id.as_str()),
            Some(dependency.id)
        );
    }
}

#[test]
fn every_dependency_explains_itself_and_can_be_installed() {
    for dependency in &REGISTRY {
        assert!(!dependency.features.is_empty(), "{}", dependency.name);
        assert!(
            dependency.minimum_reason.ends_with('.'),
            "{}",
            dependency.name
        );
        assert!(!dependency.guidance.is_empty(), "{}", dependency.name);
        for guidance in dependency.guidance {
            assert!(
                !guidance.downloads.is_empty(),
                "{} needs an official link on {}",
                dependency.name,
                guidance.os.label()
            );
            for link in guidance.downloads {
                assert!(link.url.starts_with("https://"), "{}", link.url);
            }
        }
        if let Minimum::Version(text) = dependency.minimum {
            assert!(Version::parse(text).is_some(), "{text}");
        }
    }
}

#[test]
fn linux_and_windows_are_both_covered() {
    for os in [Os::Linux, Os::Windows] {
        let applicable: Vec<_> = REGISTRY
            .iter()
            .filter(|dependency| dependency.applies_to(os))
            .map(|dependency| dependency.id)
            .collect();
        assert!(applicable.contains(&DependencyId::Git));
        assert!(applicable.contains(&DependencyId::Blender));
        assert_eq!(applicable.contains(&DependencyId::Alsa), os == Os::Linux);
    }
    for dependency in &REGISTRY {
        if let Probe::Executable { known, .. } | Probe::PkgConfig { known, .. } = dependency.probe {
            for (os, _) in known {
                assert!(
                    dependency.applies_to(*os),
                    "{} lists a path for {os:?}",
                    dependency.name
                );
            }
        }
    }
}
