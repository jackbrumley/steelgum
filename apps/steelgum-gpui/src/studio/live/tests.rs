use std::path::Path;

use steelgum::look::{LookAttachment, LookLayer, LookOffset};

use super::*;

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/steelgum-model/fixtures"
);

fn root() -> &'static Path {
    Path::new(FIXTURES)
}

fn staging() -> Staging {
    Staging {
        time: 0.,
        travel: Travel::InPlace,
        ground: true,
        skeleton: true,
        joint: None,
        clearance: None,
    }
}

fn worn(offset: [f32; 3]) -> AssetLook {
    AssetLook {
        layers: vec![LookLayer {
            path: "sleeve.glb".into(),
            hide_joints: Vec::new(),
        }],
        attachments: vec![LookAttachment {
            id: "cap".into(),
            asset: "sleeve.glb".into(),
            joint: "head".into(),
            offset: LookOffset {
                translation: offset,
                ..LookOffset::default()
            },
        }],
        ..AssetLook::of("Column", "column.glb".into())
    }
}

fn points(frame: &LiveFrame, part: usize) -> Vec<Vec3> {
    frame.parts[part]
        .positions
        .iter()
        .map(|point| Vec3::from_array(*point))
        .collect()
}

#[test]
fn a_dressed_look_at_rest_draws_every_part_with_its_ground_and_skeleton() -> Result<()> {
    let subject = LiveSubject::load(root(), &worn([0.; 3]), None, &Followed::default())?;
    assert!(subject.joints.iter().any(|joint| joint == "head"));
    assert!(subject.clip.is_none());
    let frame = subject.frame(&staging())?;
    let bare = subject.frame(&Staging {
        ground: false,
        ..staging()
    })?;
    assert_eq!(
        frame.parts.len(),
        bare.parts.len() + 1,
        "the ground is one part"
    );
    assert!(!frame.overlay.lines.is_empty(), "the skeleton draws bones");
    let bounds = subject.bounds(Travel::InPlace);
    assert!(bounds.size().iter().all(|side| *side > 0.));
    Ok(())
}

#[test]
fn an_attachment_moves_with_its_offset_and_unknown_joints_fail() -> Result<()> {
    let flat = staging();
    let plain = LiveSubject::load(root(), &worn([0.; 3]), None, &Followed::default())?;
    let raised = LiveSubject::load(root(), &worn([0., 0.5, 0.]), None, &Followed::default())?;
    let (plain, raised) = (plain.frame(&flat)?, raised.frame(&flat)?);
    // The attachment is drawn after the base and layer, before the ground.
    let last = plain.parts.len() - 2;
    for (before, after) in points(&plain, last).iter().zip(points(&raised, last)) {
        assert!(((after - *before).length() - 0.5).abs() < 1e-4);
    }
    let mut wrong = worn([0.; 3]);
    wrong.attachments[0].joint = "hand_r".into();
    let error = LiveSubject::load(root(), &wrong, None, &Followed::default())
        .err()
        .map(|error| format!("{error:#}"))
        .unwrap_or_default();
    assert!(error.contains("cap") && error.contains("hand_r"), "{error}");
    Ok(())
}

#[test]
fn a_clip_plays_live_with_trails_contacts_and_a_marked_joint() -> Result<()> {
    let clip = ClipChoice::Animation {
        asset: "column.glb".into(),
        name: "Bend".into(),
    };
    let followed = Followed {
        trails: vec!["head".into()],
        contacts: vec!["hips".into()],
    };
    let look = AssetLook::of("Column", "column.glb".into());
    let subject = LiveSubject::load(root(), &look, Some(&clip), &followed)?;
    let info = subject.clip.clone().expect("the clip is reported");
    assert_eq!((info.name.as_str(), info.duration), ("Bend", 1.));
    let head = subject.joint("head")?;
    let start = subject.frame(&staging())?;
    let end = subject.frame(&Staging {
        time: 1.,
        ..staging()
    })?;
    let marked = subject.frame(&Staging {
        time: 1.,
        joint: Some(head),
        ..staging()
    })?;
    assert_ne!(
        points(&start, 0),
        points(&end, 0),
        "the clip bends the column"
    );
    assert!(!end.overlay.rings.is_empty(), "contacts draw rings");
    assert_eq!(
        marked.overlay.dots.len(),
        end.overlay.dots.len() + 1,
        "the head is marked"
    );
    assert!(subject.joint("tail").is_err());
    assert!(
        subject
            .frame(&Staging {
                joint: Some(10_000),
                ..staging()
            })
            .is_err()
    );
    Ok(())
}

#[test]
fn clearance_colours_only_layer_vertices() -> Result<()> {
    let subject = LiveSubject::load(root(), &worn([0.; 3]), None, &Followed::default())?;
    let plain = subject.frame(&staging())?;
    let measured = subject.frame(&Staging {
        clearance: Some(0.05),
        ..staging()
    })?;
    // The base, the first part, is never recoloured.
    assert_eq!(plain.parts[0].colors, measured.parts[0].colors);
    for (before, after) in plain.parts.iter().zip(&measured.parts) {
        for (old, new) in before.colors.iter().zip(&after.colors) {
            assert!(old == new || *new == THROUGH || *new == WITHIN_GAP);
        }
    }
    Ok(())
}
