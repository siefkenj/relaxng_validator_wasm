use super::{check_simple, ValidationError, VirtualFileSystem};

fn not_allowed_errors(schema: &str, doc: &str) -> Vec<ValidationError> {
    let vfs = VirtualFileSystem::from_single("main.rnc", schema);
    check_simple(vfs, "main.rnc", doc)
        .unwrap_err()
        .into_iter()
        .filter(|e| matches!(e, ValidationError::NotAllowed { .. }))
        .collect()
}

fn token_start(err: &ValidationError) -> Option<u64> {
    if let ValidationError::NotAllowed { token, .. } = err {
        if let Some(v) = token
            .get("span")
            .and_then(|s| s.get("start"))
            .and_then(|v| v.as_u64())
        {
            return Some(v);
        }
        if let Some(v) = token
            .get("text")
            .and_then(|s| s.get("start"))
            .and_then(|v| v.as_u64())
        {
            return Some(v);
        }
    }
    None
}

const RECIPE: &str = r#"start = element recipe {
    attribute servings { text },
    element title { text },
    element ingredient { text }+,
    element step { text }*
}"#;

fn expected_elements_of(err: &ValidationError) -> &[String] {
    let ValidationError::NotAllowed {
        expected_elements, ..
    } = err
    else {
        panic!("expected NotAllowed");
    };
    expected_elements
}

fn errors_on(errs: &[ValidationError], token_type: &str) -> Vec<ValidationError> {
    errs.iter()
        .filter(|e| matches!(e, ValidationError::NotAllowed { token, .. } if token["type"] == token_type))
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------
// Expected elements
// ---------------------------------------------------------------------------

#[test]
fn misspelled_attribute_does_not_cascade_into_children() {
    // Apart from the misspelled attribute this document is valid, so the misspelling
    // should be the only thing reported.
    let errs = not_allowed_errors(
        RECIPE,
        r#"<recipe serving="2"><title>t</title><ingredient>i</ingredient></recipe>"#,
    );

    assert_eq!(
        errs.len(),
        1,
        "expected only the attribute error, got {errs:?}"
    );
    let ValidationError::NotAllowed {
        token,
        expected_attributes,
        ..
    } = &errs[0]
    else {
        panic!("expected NotAllowed");
    };
    assert_eq!(token["type"], "Attribute", "got {errs:?}");
    assert!(
        expected_attributes.contains(&"servings".to_string()),
        "expected 'servings' to be suggested, got {expected_attributes:?}"
    );
}

#[test]
fn misspelled_attribute_reports_accurate_child_expectations() {
    // This document is also missing <title>, so an error on <ingredient> is legitimate —
    // but it must expect `title`, not re-expect `recipe` as it did before recovery existed.
    let errs = not_allowed_errors(
        RECIPE,
        r#"<recipe serving="2"><ingredient>i</ingredient></recipe>"#,
    );

    let attr_errs = errors_on(&errs, "Attribute");
    assert_eq!(
        attr_errs.len(),
        1,
        "expected one attribute error, got {errs:?}"
    );

    let el_errs = errors_on(&errs, "ElementStart");
    assert_eq!(
        el_errs.len(),
        1,
        "expected one child element error, got {errs:?}"
    );
    assert_eq!(
        expected_elements_of(&el_errs[0]),
        ["title".to_string()],
        "got {errs:?}"
    );

    assert!(
        !errs
            .iter()
            .any(|e| expected_elements_of(e).contains(&"recipe".to_string())),
        "no error should still be expecting <recipe>, got {errs:?}"
    );
}

#[test]
fn wholly_missing_attribute_does_not_cascade_into_children() {
    // Unlike a misspelled attribute, there is no bad Attribute token to blame here —
    // `servings` is simply never given. The single reported error must not still be
    // expecting <recipe>, and <title>/<ingredient> must validate cleanly.
    let errs = not_allowed_errors(
        RECIPE,
        r#"<recipe><title>t</title><ingredient>i</ingredient></recipe>"#,
    );

    assert_eq!(
        errs.len(),
        1,
        "expected only the missing-attribute error, got {errs:?}"
    );
    assert!(
        !expected_elements_of(&errs[0]).contains(&"recipe".to_string()),
        "the single error should not still be expecting <recipe>, got {errs:?}"
    );
}

#[test]
fn expected_elements_narrow_to_sequence_position() {
    // `title` must come first; `ingredient` and `step` are only valid later in the
    // sequence and must not be offered here.
    let errs = not_allowed_errors(
        RECIPE,
        r#"<recipe servings="2"><ingredient>i</ingredient></recipe>"#,
    );

    let el_errs = errors_on(&errs, "ElementStart");
    assert_eq!(el_errs.len(), 1, "expected one element error, got {errs:?}");
    assert_eq!(
        expected_elements_of(&el_errs[0]),
        ["title".to_string()],
        "got {errs:?}"
    );
}

#[test]
fn expected_elements_listed_on_wrong_element() {
    let schema = r#"start = element root { element foo { text } | element bar { text } }"#;
    let doc = r#"<?xml version="1.0"?><root><baz/></root>"#;

    let errs = not_allowed_errors(schema, doc);
    assert!(!errs.is_empty(), "expected at least one NotAllowed error");

    let ValidationError::NotAllowed {
        expected_elements, ..
    } = &errs[0]
    else {
        panic!("expected NotAllowed");
    };

    assert!(
        expected_elements.contains(&"foo".to_string())
            && expected_elements.contains(&"bar".to_string()),
        "expected 'foo' and 'bar' in expected_elements, got: {expected_elements:?}"
    );
}

#[test]
fn expected_elements_empty_when_content_is_text() {
    let schema = r#"start = element root { text }"#;
    let doc = r#"<?xml version="1.0"?><root><unexpected/></root>"#;

    let errs = not_allowed_errors(schema, doc);
    assert!(!errs.is_empty());

    let ValidationError::NotAllowed {
        expected_elements, ..
    } = &errs[0]
    else {
        panic!("expected NotAllowed");
    };
    assert!(
        expected_elements.is_empty(),
        "expected no expected_elements, got: {expected_elements:?}"
    );
}

// ---------------------------------------------------------------------------
// Expected attributes
// ---------------------------------------------------------------------------

#[test]
fn expected_attributes_listed_on_bad_attribute() {
    let schema = r#"start = element book { attribute isbn { text }, attribute year { text }?, element title { text } }"#;
    // `bad-attr` is not in the schema; the validator should reject it.
    let doc = r#"<?xml version="1.0"?><book bad-attr="x"><title>Hi</title></book>"#;

    let errs = not_allowed_errors(schema, doc);
    assert!(!errs.is_empty(), "expected at least one NotAllowed error");

    let attr_err = errs
        .iter()
        .find(|e| {
            if let ValidationError::NotAllowed { token, .. } = e {
                token["type"] == "Attribute"
            } else {
                false
            }
        })
        .expect("expected a NotAllowed error on an Attribute token");

    let ValidationError::NotAllowed {
        expected_attributes,
        ..
    } = attr_err
    else {
        panic!("expected NotAllowed");
    };

    assert!(
        expected_attributes.contains(&"isbn".to_string())
            && expected_attributes.contains(&"year".to_string()),
        "expected 'isbn' and 'year' in expected_attributes, got: {expected_attributes:?}"
    );
}

#[test]
fn expected_attributes_empty_for_element_errors() {
    let schema = r#"start = element root { element child { text } }"#;
    let doc = r#"<?xml version="1.0"?><root><wrong/></root>"#;

    let errs = not_allowed_errors(schema, doc);
    assert!(!errs.is_empty());

    let el_err = errs
        .iter()
        .find(|e| {
            if let ValidationError::NotAllowed { token, .. } = e {
                token["type"] == "ElementStart"
            } else {
                false
            }
        })
        .expect("expected a NotAllowed error on an ElementStart token");

    let ValidationError::NotAllowed {
        expected_attributes,
        ..
    } = el_err
    else {
        panic!("expected NotAllowed");
    };
    assert!(
        expected_attributes.is_empty(),
        "expected no expected_attributes, got: {expected_attributes:?}"
    );
}

#[test]
fn valid_document_returns_ok() {
    let schema = r#"start = element root { attribute id { text }, element child { text } }"#;
    let doc = r#"<?xml version="1.0"?><root id="x"><child>hello</child></root>"#;
    assert!(check_simple(
        VirtualFileSystem::from_single("main.rnc", schema),
        "main.rnc",
        doc
    )
    .is_ok());
}

#[test]
fn keeps_multiple_distinct_locations() {
    let schema = r#"start = element root { empty }"#;
    let doc = r#"<?xml version="1.0"?><root><x/><y/></root>"#;

    let errs = not_allowed_errors(schema, doc);
    let mut starts: Vec<u64> = errs.iter().filter_map(token_start).collect();
    starts.sort_unstable();
    starts.dedup();
    assert!(
        starts.len() >= 2,
        "expected multiple retained errors at distinct locations, got errs={errs:?}"
    );
}

#[test]
fn omits_most_cascading_text_and_endtag_errors() {
    let schema = r#"start = element root { element child { empty } }"#;
    let doc = r#"<?xml version="1.0"?><root><wrong/>text</root>"#;

    let errs = not_allowed_errors(schema, doc);
    let text_or_end = errs
        .iter()
        .filter(|e| {
            if let ValidationError::NotAllowed { token, .. } = e {
                token["type"] == "Text" || token["type"] == "ElementEnd"
            } else {
                false
            }
        })
        .count();

    assert_eq!(
        text_or_end, 0,
        "expected cascading Text/ElementEnd errors to be omitted, got {errs:?}"
    );
}
