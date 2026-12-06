use super::*;

const MANIFEST: &str = r#"{
  "version": 1,
  "name": "Test",
  "input": {
    "actions": [
      {"id":"fire","label":"Fire","bindings":["MouseLeft"]},
      {"id":"jump","label":"Jump","bindings":["Space"]}
    ]
  },
  "list": [1, 2, 3]
}
"#;

fn edited(text: &str, edit: impl FnOnce(&mut Node), numbers: Numbers) -> String {
    let mut node = Node::parse(text).unwrap();
    edit(&mut node);
    let changed = rewrite(text, &node, numbers).unwrap();
    assert_eq!(Node::parse(&changed).unwrap(), node, "{changed}");
    changed
}

fn entry<'a>(node: &'a mut Node, key: &str) -> &'a mut Node {
    let Node::Object(entries) = node else {
        panic!("expected an object")
    };
    &mut entries.iter_mut().find(|(name, _)| name == key).unwrap().1
}

fn items(node: &mut Node) -> &mut Vec<Node> {
    let Node::Array(items) = node else {
        panic!("expected an array")
    };
    items
}

#[test]
fn keeps_key_order_and_number_literals() {
    let node = Node::parse(r#"{"b": 1.50, "a": [0, -2e3]}"#).unwrap();
    assert_eq!(node.to_json(), r#"{"b":1.50,"a":[0,-2e3]}"#);
    assert_eq!(node.pointer("/a/1"), Some(&Node::Number("-2e3".into())));
    assert!(Node::parse(r#"{"a":1,"a":2}"#).is_err());
}

#[test]
fn an_unchanged_tree_keeps_the_text() {
    let changed = edited(MANIFEST, |_| {}, Numbers::Exact);
    assert_eq!(changed, MANIFEST);
}

#[test]
fn replaces_one_scalar_in_place() {
    let changed = edited(
        MANIFEST,
        |node| *entry(node, "name") = Node::String("Renamed".into()),
        Numbers::Exact,
    );
    assert_eq!(changed, MANIFEST.replace("\"Test\"", "\"Renamed\""));
}

#[test]
fn appends_an_item_in_its_neighbours_style() {
    let changed = edited(
        MANIFEST,
        |node| {
            let actions = items(entry(entry(node, "input"), "actions"));
            actions
                .push(Node::parse(r#"{"id":"crouch","label":"Crouch","bindings":["C"]}"#).unwrap());
        },
        Numbers::Exact,
    );
    assert!(
        changed.contains(
            "{\"id\":\"jump\",\"label\":\"Jump\",\"bindings\":[\"Space\"]},\n      {\"id\":\"crouch\",\"label\":\"Crouch\",\"bindings\":[\"C\"]}\n    ]"
        ),
        "{changed}"
    );
}

#[test]
fn removes_and_inserts_items_without_touching_others() {
    let removed = edited(
        MANIFEST,
        |node| {
            items(entry(node, "list")).remove(0);
        },
        Numbers::Exact,
    );
    assert!(removed.contains("\"list\": [2, 3]"), "{removed}");
    let last = edited(
        MANIFEST,
        |node| {
            items(entry(node, "list")).pop();
        },
        Numbers::Exact,
    );
    assert!(last.contains("\"list\": [1, 2]"), "{last}");
    let inserted = edited(
        MANIFEST,
        |node| items(entry(node, "list")).insert(1, Node::Number("9".into())),
        Numbers::Exact,
    );
    assert!(inserted.contains("\"list\": [1, 9, 2, 3]"), "{inserted}");
}

#[test]
fn adds_and_removes_object_keys() {
    let added = edited(
        MANIFEST,
        |node| {
            let Node::Object(entries) = node else {
                unreachable!()
            };
            entries.push((
                "data".into(),
                Node::parse(r#"[{"id":"a","path":"a.json"}]"#).unwrap(),
            ));
        },
        Numbers::Exact,
    );
    assert!(
        added.ends_with("\"list\": [1, 2, 3],\n  \"data\": [\n    {\"id\": \"a\", \"path\": \"a.json\"}\n  ]\n}\n"),
        "{added}"
    );

    let removed = edited(
        MANIFEST,
        |node| {
            let Node::Object(entries) = node else {
                unreachable!()
            };
            entries.retain(|(key, _)| key != "list" && key != "name");
        },
        Numbers::Exact,
    );
    assert_eq!(
        removed,
        "{\n  \"version\": 1,\n  \"input\": {\n    \"actions\": [\n      {\"id\":\"fire\",\"label\":\"Fire\",\"bindings\":[\"MouseLeft\"]},\n      {\"id\":\"jump\",\"label\":\"Jump\",\"bindings\":[\"Space\"]}\n    ]\n  }\n}\n"
    );
}

#[test]
fn f32_numbers_ignore_float_noise() {
    let text = r#"{"center": [0, 1.6, -6]}"#;
    let node = Node::parse(r#"{"center": [0.0, 1.6, -6.0]}"#).unwrap();
    assert_eq!(rewrite(text, &node, Numbers::F32).unwrap(), text);
    let moved = Node::parse(r#"{"center": [0.0, 1.7, -6.0]}"#).unwrap();
    assert_eq!(
        rewrite(text, &moved, Numbers::F32).unwrap(),
        r#"{"center": [0, 1.7, -6]}"#
    );
}

#[test]
fn rejects_malformed_pointers() {
    assert_eq!(pointer_tokens("/a~1b/c~0").unwrap(), vec!["a/b", "c~"]);
    assert!(pointer_tokens("a").is_err());
    assert!(pointer_tokens("/a~2").is_err());
}

#[test]
fn strings_render_with_serde_json_escapes() {
    let texts = [
        "plain",
        "quote \" slash \\ /",
        "lines\n\r\t",
        "\u{08}\u{0c}\u{01}\u{1f}",
        "\u{7f} é 🎮",
    ];
    for text in texts {
        let node = Node::String(text.to_owned());
        assert_eq!(node.to_json(), serde_json::to_string(text).unwrap());
        assert_eq!(node.to_pretty(), serde_json::to_string(text).unwrap());
    }
    let key = Node::Object(vec![("a\"b\n".to_owned(), Node::Null)]);
    assert_eq!(key.to_json(), r#"{"a\"b\n":null}"#);
}

#[test]
fn compact_text_gets_compact_arrays_without_inner_spaces() {
    let compact = r#"{"kind":"k","joints":[],"parts":[[0.5,1]],"tags":["a"]}"#;
    let changed = edited(
        compact,
        |node| {
            *entry(node, "joints") = Node::parse(r#"["hip", "knee"]"#).unwrap();
            items(entry(node, "parts")).push(Node::parse("[2, 3]").unwrap());
            items(entry(node, "tags")).push(Node::String("b".into()));
        },
        Numbers::Exact,
    );
    assert_eq!(
        changed,
        r#"{"kind":"k","joints":["hip","knee"],"parts":[[0.5,1],[2,3]],"tags":["a","b"]}"#
    );
}

#[test]
fn spaced_text_keeps_its_spaces_and_a_colon_in_a_string_is_no_evidence() {
    let spaced = r#"{"url": "https://example.com", "joints": [], "list": [1]}"#;
    let changed = edited(
        spaced,
        |node| {
            *entry(node, "joints") = Node::parse(r#"["hip","knee"]"#).unwrap();
            items(entry(node, "list")).push(Node::parse("[2,3]").unwrap());
        },
        Numbers::Exact,
    );
    assert_eq!(
        changed,
        r#"{"url": "https://example.com", "joints": ["hip", "knee"], "list": [1, [2, 3]]}"#
    );
}
