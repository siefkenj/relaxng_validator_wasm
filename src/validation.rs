use crate::error_filter::trim_redundant_errors;
use crate::expected_attrs;
use crate::validation_types::{SpanInfo, ValidationError};
use crate::vfs::VirtualFileSystem;
use crate::xmlparser_serde;
use crate::xmlparser_serde::SerToken;
use relaxng_model::{model, Compiler, Syntax};
use relaxng_validator_lib::{SchemaError, Validator, ValidatorError};

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;

fn extract_expected_elements(
    v: &Validator<'_>,
    doc: &str,
    err: &ValidatorError<'_>,
) -> Vec<String> {
    const MAX_SAMPLES: usize = 64;
    let mut names = HashSet::new();
    let mut expected_total = None;

    for _ in 0..MAX_SAMPLES {
        let (_, diagnostics) = v.diagnostic("doc".to_string(), doc.to_string(), err);
        let Some(rest) = diagnostics
            .iter()
            .find(|d| d.level == codemap_diagnostic::Level::Help)
            .and_then(|d| d.message.strip_prefix("Expected Element "))
        else {
            break;
        };

        let (visible, more_part) = rest.split_once(" .. or one of ").unwrap_or((rest, ""));
        names.extend(visible.split_whitespace().map(|s| s.to_string()));

        let more = more_part
            .split_whitespace()
            .next()
            .and_then(|n| n.parse::<usize>().ok());

        if let Some(more_count) = more {
            expected_total.get_or_insert(names.len() + more_count);
        }

        let Some(total) = expected_total else {
            break;
        };
        if names.len() >= total {
            break;
        }
    }

    let mut names: Vec<String> = names.into_iter().collect();
    names.sort_unstable();
    names
}

/// Converts a library `ValidatorError` into the crate's serializable error type.
fn to_validation_error(
    err: ValidatorError<'_>,
    expected_elements: Vec<String>,
    expected_attributes: Vec<String>,
) -> ValidationError {
    match err {
        ValidatorError::Xml(e) => ValidationError::Xml {
            message: e.to_string(),
        },
        ValidatorError::NotAllowed(token) => ValidationError::NotAllowed {
            token: serde_json::to_value(&SerToken::from(token)).unwrap(),
            expected_elements,
            expected_attributes,
        },
        ValidatorError::UndefinedNamespacePrefix { prefix } => {
            ValidationError::UndefinedNamespacePrefix {
                prefix: serde_json::to_value(&xmlparser_serde::SerStrSpan::from(prefix)).unwrap(),
            }
        }
        ValidatorError::UndefinedEntity { name, span } => ValidationError::UndefinedEntity {
            name: name.to_string(),
            span: SpanInfo {
                start: span.start,
                end: span.end,
            },
        },
        ValidatorError::InvalidOrUnclosedEntity { span } => {
            ValidationError::InvalidOrUnclosedEntity {
                span: SpanInfo {
                    start: span.start,
                    end: span.end,
                },
            }
        }
        ValidatorError::TextBufferOverflow => ValidationError::TextBufferOverflow,
        ValidatorError::Schema(SchemaError::TooManyPatterns) => ValidationError::TooManyPatterns,
    }
}

// ---------------------------------------------------------------------------
// CompiledValidator
// ---------------------------------------------------------------------------

/// A compiled grammar that can validate XML documents repeatedly.
pub struct CompiledValidator {
    schema_start: Rc<RefCell<Option<model::DefineRule>>>,
}

impl CompiledValidator {
    /// Validate `doc` (XML string) against this compiled grammar.
    pub fn validate(&self, doc: &str) -> Result<(), Vec<ValidationError>> {
        run_validation(self.schema_start.clone(), doc)
    }
}

// ---------------------------------------------------------------------------
// Inner validation loop (shared by check_simple and CompiledValidator)
// ---------------------------------------------------------------------------

fn run_validation(
    schema_start: Rc<RefCell<Option<model::DefineRule>>>,
    doc: &str,
) -> Result<(), Vec<ValidationError>> {
    // Keep a clone of the model for attribute expectation lookup.
    let schema_model = schema_start.clone();

    // Build a lookup from attribute token span start -> owning element local name.
    let attr_span_to_element: HashMap<usize, String> = {
        let mut map = HashMap::new();
        let mut current_el: Option<String> = None;
        for tok_result in xmlparser::Tokenizer::from(doc) {
            match tok_result {
                Ok(xmlparser::Token::ElementStart { local, .. }) => {
                    current_el = Some(local.as_str().to_string());
                }
                Ok(xmlparser::Token::Attribute { span, .. }) => {
                    if let Some(ref el) = current_el {
                        map.insert(span.start(), el.clone());
                    }
                }
                Ok(xmlparser::Token::ElementEnd { .. }) => {
                    current_el = None;
                }
                _ => {}
            }
        }
        map
    };

    let reader = xmlparser::Tokenizer::from(doc);
    let mut v = Validator::new(schema_start, reader).unwrap();
    let mut errors = Vec::new();
    while let Some(i) = v.validate_next() {
        if let Err(err) = i {
            let (expected_elements, expected_attributes) = match &err {
                ValidatorError::NotAllowed(xmlparser::Token::Attribute { span, .. }) => {
                    let el_local = attr_span_to_element
                        .get(&span.start())
                        .map(|s| s.as_str())
                        .unwrap_or("");
                    let mut attrs = {
                        let borrowed = schema_model.borrow();
                        if let Some(dr) = borrowed.as_ref() {
                            let mut visited = HashSet::new();
                            expected_attrs::find_expected_attrs(
                                dr.pattern(),
                                el_local,
                                &mut visited,
                            )
                        } else {
                            vec![]
                        }
                    };
                    attrs.sort_unstable();
                    attrs.dedup();
                    (vec![], attrs)
                }
                ValidatorError::NotAllowed(_) => (extract_expected_elements(&v, doc, &err), vec![]),
                _ => (vec![], vec![]),
            };
            errors.push(to_validation_error(
                err,
                expected_elements,
                expected_attributes,
            ));
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(trim_redundant_errors(errors))
    }
}

// ---------------------------------------------------------------------------
// Compile a VFS JSON string into a CompiledValidator
// ---------------------------------------------------------------------------

fn compile_vfs(vfs: VirtualFileSystem, schema_path: &str) -> CompiledValidator {
    let mut c = Compiler::new(vfs, Syntax::Auto);
    let input = Path::new(schema_path);
    let compiled = match c.compile(input) {
        Ok(s) => s,
        Err(e) => {
            c.dump_diagnostic(&e);
            panic!("{e:?}");
        }
    };
    CompiledValidator {
        schema_start: compiled.start,
    }
}

/// Parse a JSON VFS string and compile the grammar (first key = entrypoint).
/// Returns a [`CompiledValidator`] whose `.validate()` can be called repeatedly.
pub fn compile_from_vfs_json(vfs_json: &str) -> CompiledValidator {
    let vfs: VirtualFileSystem = serde_json_wasm::from_str(vfs_json).expect("invalid JSON VFS");
    let first_key = vfs
        .first_key()
        .expect("VFS JSON object has no entries")
        .to_string();
    compile_vfs(vfs, &first_key)
}

// ---------------------------------------------------------------------------
// Public one-shot and legacy API
// ---------------------------------------------------------------------------

/// Parse a JSON VFS string, compile the grammar (first key = entrypoint),
/// and validate `doc` in one step.
pub fn validate_with_vfs_json(vfs_json: &str, doc: &str) -> Result<(), Vec<ValidationError>> {
    compile_from_vfs_json(vfs_json).validate(doc)
}

/// Validates `doc` (XML) against the schema at `schema_path` within `vfs`.
///
/// Returns:
/// - `Ok(())` if valid
/// - `Err(Vec<ValidationError>)` with filtered, non-redundant errors if invalid
pub fn check_simple(
    vfs: VirtualFileSystem,
    schema_path: &str,
    doc: &str,
) -> Result<(), Vec<ValidationError>> {
    compile_vfs(vfs, schema_path).validate(doc)
}

/// Validates like [`check_simple`], but returns a JSON string on failure.
///
/// Error shape: `{ "errors": [...] }`.
pub fn check_with_json_return(schema: &str, doc: &str) -> Result<(), String> {
    #[derive(serde::Serialize)]
    struct ErrorsResponse<'a> {
        errors: &'a [ValidationError],
    }
    let vfs = VirtualFileSystem::from_single("main.rnc", schema);
    check_simple(vfs, "main.rnc", doc)
        .map_err(|errors| serde_json_wasm::to_string(&ErrorsResponse { errors: &errors }).unwrap())
}
