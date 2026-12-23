//! Translation catalog and the `organization:lang:publish` console command.
//!
//! `laravel-rust-organization` uses Laravel for Rust's localization system (`laravel::lang`) for
//! invitation emails and JSON error responses, and bundles starter package translations in `lang/`
//! registered via `app.translations(laravel::embed!("lang"))`.
//!
//! Consuming applications can override any translation by adding entries to their own
//! `lang/<locale>.json` files, or run `laravel organization:lang:publish <locale>` to merge all
//! package message keys into `lang/<locale>.json` without modifying existing translations.

use std::cmp::Ordering;
use std::io::ErrorKind;
use std::path::Path;

use laravel::console::{Console, clap};
use serde::Serialize as _;
use serde_json::ser::PrettyFormatter;
use serde_json::{Map, Serializer, Value};

const PLURAL_CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

/// All singular English messages translated by `laravel-rust-organization`.
///
/// Kept in sync with `src/` and `resources/views/` by unit tests.
pub const TEXTS: &[&str] = &[
    ":inviter invited you to join :organization as :role.",
    "Accept invitation",
    "An active invitation already exists for `:email`.",
    "Authentication is required.",
    "Cannot remove or demote the last owner of an organization.",
    "Cannot remove the last remaining team in this organization.",
    "Dynamic access control is disabled.",
    "Feature `:feature` is not active for this tenant.",
    "If the button doesn't work, paste this URL into your browser:",
    "Invalid user identifier: :reason",
    "Invitation not found.",
    "Member not found.",
    "No active organization is selected.",
    "Only an organization owner may assign or modify the owner role.",
    "Organization not found.",
    "Organization slug `:slug` is already taken.",
    "Organization slug `:slug` is invalid.",
    "Role `:role` already exists in this organization.",
    "Role `:role` is currently assigned to members or active invitations and cannot be deleted.",
    "Role `:role` is reserved and cannot be created or modified dynamically.",
    "Role `:role` not found.",
    "Team not found.",
    "Teams are disabled.",
    "This invitation belongs to a different email address.",
    "This invitation has expired.",
    "This invitation is no longer pending.",
    "This organization has reached its maximum number of dynamic roles.",
    "This organization has reached its maximum number of teams.",
    "This organization has reached its membership limit.",
    "This team has reached its maximum number of members.",
    "Unknown permission `:resource::action`.",
    "Unknown role `:role`.",
    "User is already a member of this organization.",
    "User is already a member of this team.",
    "User is not a member of this team.",
    "You are not a member of this organization.",
    "You do not have permission to perform this action.",
    "You have been invited to join :organization as :role.",
    "You have reached the maximum number of organizations.",
    "You have reached the maximum number of pending invitations.",
    "You must verify your email address before performing this invitation action.",
    "You've been invited to join :organization",
];

/// All plural English message keys translated by `laravel-rust-organization`.
///
/// Kept in sync with `src/` and `resources/views/` by unit tests.
pub const PLURALS: &[&str] = &[
    "This invitation expires in :count hours. If you were not expecting this invitation, you can safely ignore this email.",
];

/// Add `laravel-rust-organization`'s messages to a language file to translate.
#[derive(clap::Parser)]
#[command(name = "organization:lang:publish")]
pub struct PublishTranslations {
    /// The language to translate into, such as `es` or `pt_BR`.
    #[arg(value_parser = parse_locale)]
    locale: String,
}

#[laravel::console::command]
impl PublishTranslations {
    #[allow(clippy::unused_async, clippy::unused_async_trait_impl)]
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let directory = laravel::config().app.base_path.join("lang");
        let file = file_for(&self.locale, &directory)
            .map_err(|err| std::io::Error::other(format!("failed to read `lang`: {err}")))?;
        let path = directory.join(&file);
        let mut translations = read(&path)
            .map_err(|err| std::io::Error::other(format!("failed to read `lang/{file}`: {err}")))?;

        let before = translations.len();
        for text in TEXTS {
            translations.entry(*text).or_insert_with(|| "".into());
        }
        for text in PLURALS {
            translations.entry(*text).or_insert_with(|| {
                let mut forms = Map::new();
                forms.insert("one".to_owned(), "".into());
                forms.insert("other".to_owned(), "".into());
                Value::Object(forms)
            });
        }
        let added = translations.len() - before;

        std::fs::create_dir_all(&directory)
            .map_err(|err| std::io::Error::other(format!("failed to create `lang`: {err}")))?;
        std::fs::write(&path, to_json(translations)?).map_err(|err| {
            std::io::Error::other(format!("failed to write `lang/{file}`: {err}"))
        })?;

        match added {
            0 => console.info(format!("No messages to add to `lang/{file}`.")),
            1 => console.success(format!("1 message added to `lang/{file}`.")),
            added => console.success(format!("{added} messages added to `lang/{file}`.")),
        }

        Ok(())
    }
}

fn parse_locale(name: &str) -> Result<String, &'static str> {
    if !is_valid_locale(name) {
        return Err("expected a language code, such as `es` or `pt_BR`");
    }

    Ok(name.to_owned())
}

fn is_valid_locale(name: &str) -> bool {
    let mut parts = name.split(['-', '_']);
    let Some(language) = parts.next() else {
        return false;
    };
    if !(2..=3).contains(&language.len()) || !language.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }

    parts.all(|subtag| {
        (2..=8).contains(&subtag.len()) && subtag.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

fn normalize_locale(locale: &str) -> String {
    locale.replace('-', "_").to_lowercase()
}

fn locale_of(file: &str) -> Option<&str> {
    file.strip_suffix(".json")
        .filter(|_| !file.starts_with('.') && !file.contains('/'))
}

fn file_for(locale: &str, directory: &Path) -> std::io::Result<String> {
    let entries = match std::fs::read_dir(directory) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(format!("{locale}.json")),
        entries => entries?,
    };
    for entry in entries {
        if let Ok(file) = entry?.file_name().into_string()
            && locale_of(&file)
                .is_some_and(|existing| normalize_locale(existing) == normalize_locale(locale))
        {
            return Ok(file);
        }
    }

    Ok(format!("{locale}.json"))
}

fn read(path: &Path) -> laravel::Result<Map<String, Value>> {
    match std::fs::read(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Map::new()),
        json => Ok(serde_json::from_slice(&json?)?),
    }
}

fn to_json(translations: Map<String, Value>) -> laravel::Result<Vec<u8>> {
    let sorted = sort(translations, |a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    let sorted: Map<String, Value> = sorted
        .into_iter()
        .map(|(text, value)| match value {
            Value::Object(forms) => (text, sort(forms, compare_forms).into()),
            value => (text, value),
        })
        .collect();

    let mut json = Vec::new();
    sorted.serialize(&mut Serializer::with_formatter(
        &mut json,
        PrettyFormatter::with_indent(b"    "),
    ))?;
    json.push(b'\n');

    Ok(json)
}

fn sort(map: Map<String, Value>, compare: impl Fn(&str, &str) -> Ordering) -> Map<String, Value> {
    let mut entries: Vec<_> = map.into_iter().collect();
    entries.sort_by(|(a, _), (b, _)| compare(a, b));

    entries.into_iter().collect()
}

fn compare_forms(a: &str, b: &str) -> Ordering {
    let number = |form: &str| form.strip_prefix('=').and_then(|n| n.parse::<f64>().ok());
    let category = |form: &str| PLURAL_CATEGORIES.iter().position(|c| *c == form);

    match (number(a), number(b)) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => category(a).cmp(&category(b)),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{PLURALS, TEXTS, is_valid_locale};

    #[test]
    fn locale_validation_matches_bcp47_like_codes() {
        for valid in ["en", "es", "fr", "pt_BR", "pt-br", "zh_Hant_TW", "ast"] {
            assert!(is_valid_locale(valid), "expected valid: {valid}");
        }
        for invalid in ["", "e", "spanish", "../es", "es/", "es_!", "en_"] {
            assert!(!is_valid_locale(invalid), "expected invalid: {invalid}");
        }
    }

    #[test]
    fn catalog_matches_every_translated_message_in_source_and_views() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        for directory in ["src", "resources/views"] {
            collect(&root.join(directory), &mut files);
        }

        let mut texts = BTreeSet::new();
        let mut plurals = BTreeSet::new();
        for file in files {
            let source = strip_tests_and_comments(&file);
            for call in ["lang::get!(", "__("] {
                texts.extend(calls(&source, call).filter_map(|args| literals(args).next()));
            }
            for call in ["lang::choice!(", "trans_choice("] {
                plurals.extend(calls(&source, call).filter_map(|args| literals(args).nth(1)));
            }
        }

        let catalog_texts: BTreeSet<String> = TEXTS.iter().map(ToString::to_string).collect();
        let catalog_plurals: BTreeSet<String> = PLURALS.iter().map(ToString::to_string).collect();

        assert_eq!(texts, catalog_texts);
        assert_eq!(plurals, catalog_plurals);
    }

    #[test]
    fn bundled_spanish_translations_cover_entire_catalog_and_are_valid_json() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let raw = fs::read_to_string(root.join("lang/es.json")).expect("lang/es.json exists");
        let map: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&raw).expect("lang/es.json is valid JSON object");

        for text in TEXTS {
            let value = map
                .get(*text)
                .unwrap_or_else(|| panic!("lang/es.json missing key `{text}`"));
            assert!(
                value.as_str().is_some_and(|s| !s.is_empty()),
                "lang/es.json has empty or non-string value for `{text}`"
            );
        }

        for plural in PLURALS {
            let obj = map
                .get(*plural)
                .and_then(|v| v.as_object())
                .unwrap_or_else(|| panic!("lang/es.json missing plural object `{plural}`"));
            assert!(
                obj.get("one")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| !s.is_empty()),
                "lang/es.json missing `one` form for `{plural}`"
            );
            assert!(
                obj.get("other")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| !s.is_empty()),
                "lang/es.json missing `other` form for `{plural}`"
            );
        }

        assert_eq!(
            map.len(),
            TEXTS.len() + PLURALS.len(),
            "lang/es.json should not contain stale keys"
        );
    }

    fn collect(directory: &Path, files: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(&path, files);
            } else if path
                .extension()
                .is_some_and(|ext| ext == "rs" || ext == "html")
            {
                files.push(path);
            }
        }
    }

    fn strip_tests_and_comments(file: &Path) -> String {
        let source = fs::read_to_string(file).unwrap();
        let source = source.split("#[cfg(test)]\nmod tests {").next().unwrap();

        source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn calls<'a>(source: &'a str, function: &'a str) -> impl Iterator<Item = &'a str> {
        source
            .match_indices(function)
            .filter_map(move |(start, _)| {
                let named = source[..start]
                    .ends_with(|character: char| character.is_alphanumeric() || character == '_');
                let arguments = source[start + function.len()..].trim_start();
                let end = arguments
                    .match_indices('\n')
                    .map(|(end, _)| end)
                    .find(|end| {
                        arguments[..*end].matches(')').count()
                            > arguments[..*end].matches('(').count()
                    });

                (!named).then(|| &arguments[..end.unwrap_or(arguments.len())])
            })
    }

    fn literals(source: &str) -> impl Iterator<Item = String> {
        source.split('"').skip(1).step_by(2).map(ToOwned::to_owned)
    }
}
