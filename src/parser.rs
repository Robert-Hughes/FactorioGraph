//! Wikitext parser for Factorio wiki Infobox pages.
//!
//! Each Infobox page (e.g. `Infobox:Iron plate`) is a MediaWiki template call
//! that looks roughly like:
//!
//! ```text
//! {{Infobox
//! |prototype-type = item
//! |internal-name = iron-plate
//! |category = Intermediate products
//! |recipe = Time, 3.2 + Iron ore, 1
//! |producers = Furnace
//! ...
//! }}
//! ```
//!
//! The recipe field follows one of two forms:
//!
//! * Without explicit output (output is 1× the item the infobox belongs to):
//!   `Time, 3.2 + Iron ore, 1`
//! * With explicit output quantity (output ≠ 1, or output name differs):
//!   `Time, 1 + Coal, 1 + Petroleum gas, 20 = Plastic bar, 2`

use crate::db::{Ingredient, Recipe};
use regex::Regex;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// Pre-compiled regexes (compiled once, reused across calls)
// ---------------------------------------------------------------------------

fn recipe_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Capture everything on the `|recipe = …` line up to the next `|`, `}}`,
    // or end-of-line.  We stop at `|` to avoid bleeding into the next field.
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\|recipe\s*=\s*([^\n|}]+)").unwrap())
}

fn internal_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\|internal-name\s*=\s*([^\n|}]+)").unwrap())
}

fn prototype_type_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\|prototype-type\s*=\s*([^\n|}]+)").unwrap())
}

fn category_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\|category\s*=\s*([^\n|}]+)").unwrap())
}

fn image_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\|image\s*=\s*([^\n|}]+)").unwrap())
}

fn space_age_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\|space-age\s*=\s*([^\n|}]+)").unwrap())
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Extract the `|internal-name` field from an Infobox wikitext, e.g.
/// `"iron-plate"`.
pub fn parse_internal_name(wikitext: &str) -> Option<String> {
    extract_field(internal_name_re(), wikitext)
}

/// Extract the `|prototype-type` field from an Infobox wikitext, e.g.
/// `"item"` or `"fluid"`.
pub fn parse_prototype_type(wikitext: &str) -> Option<String> {
    extract_field(prototype_type_re(), wikitext)
}

/// Extract the `|category` field from an Infobox wikitext, e.g.
/// `"Intermediate products"`.
pub fn parse_category(wikitext: &str) -> Option<String> {
    extract_field(category_re(), wikitext)
}

/// Extract the `|image` field from an Infobox wikitext, e.g.
/// `"Iron plate.png"`.
pub fn parse_image(wikitext: &str) -> Option<String> {
    extract_field(image_re(), wikitext)
}

/// Returns `true` if the infobox contains `|space-age = yes`.
pub fn parse_space_age(wikitext: &str) -> bool {
    extract_field(space_age_re(), wikitext)
        .map(|v| v.eq_ignore_ascii_case("yes"))
        .unwrap_or(false)
}

/// Attempt to parse a [`Recipe`] from an Infobox wikitext.
///
/// Returns `None` when:
/// * no `|recipe` field is present (e.g. raw resources, pure byproduct fluids)
/// * the recipe string is malformed or contains no real ingredients
///
/// `item_name` is used as the default output name when the recipe does not
/// contain an explicit `= OutputItem, qty` suffix.
pub fn parse_recipe(item_name: &str, wikitext: &str) -> Option<Recipe> {
    let raw = extract_field(recipe_re(), wikitext)?;
    parse_recipe_str(item_name, &raw)
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Pull the first capture group from `re` applied to `wikitext`, trim it, and
/// return it if non-empty.
fn extract_field(re: &Regex, wikitext: &str) -> Option<String> {
    let cap = re.captures(wikitext)?;
    let value = cap.get(1)?.as_str().trim().to_owned();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

// ---------------------------------------------------------------------------
// Recipe string parser
// ---------------------------------------------------------------------------

/// Parse a raw recipe string into a [`Recipe`].
///
/// The grammar (informally):
///
/// ```text
/// recipe  = entry ('+' entry)* ('=' out_entry)?
/// entry   = name ',' number
/// out_entry = name ',' number
/// ```
///
/// Where the first entry whose name is exactly `"time"` (case-insensitive) is
/// interpreted as the crafting duration, and all other entries before the `=`
/// are ingredients.
fn parse_recipe_str(item_name: &str, recipe_str: &str) -> Option<Recipe> {
    // -----------------------------------------------------------------------
    // 1. Split on '=' to separate the input side from the optional output spec.
    // -----------------------------------------------------------------------
    let (inputs_part, output_part) = match recipe_str.find('=') {
        Some(idx) => (&recipe_str[..idx], Some(recipe_str[idx + 1..].trim())),
        None => (recipe_str, None),
    };

    // -----------------------------------------------------------------------
    // 2. Determine output item and quantity.
    // -----------------------------------------------------------------------
    let (output, output_amount) = match output_part {
        Some(out_str) if !out_str.is_empty() => {
            // If there are multiple outputs (e.g. "A, 1 + B, 2"), just take the first one.
            let first_out = out_str.split('+').next().unwrap_or(out_str).trim();
            match parse_entry(first_out) {
                Some((name, qty)) => (name, qty),
                // Malformed output spec – fall back to the default.
                None => (item_name.to_owned(), 1.0),
            }
        }
        _ => (item_name.to_owned(), 1.0),
    };

    // -----------------------------------------------------------------------
    // 3. Parse the input entries (split on '+').
    // -----------------------------------------------------------------------
    let mut crafting_time: Option<f64> = None;
    let mut ingredients: Vec<Ingredient> = Vec::new();
    let mut had_parse_error = false;

    for raw_entry in inputs_part.split('+') {
        let entry = raw_entry.trim();
        if entry.is_empty() {
            continue;
        }

        match parse_entry(entry) {
            None => {
                // Log and continue; one bad token shouldn't discard the whole
                // recipe.
                eprintln!(
                    "  [parser] could not parse recipe entry {:?} for item {:?}",
                    entry, item_name
                );
                had_parse_error = true;
            }
            Some((name, amount)) => {
                if name.eq_ignore_ascii_case("time") {
                    crafting_time = Some(amount);
                } else {
                    ingredients.push(Ingredient { name, amount });
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // 4. Validate: we need at least one ingredient and a crafting time.
    // -----------------------------------------------------------------------
    if ingredients.is_empty() {
        if !had_parse_error {
            // Genuinely no ingredients – could be a recipe like "Time, X" with
            // nothing else (unusual; skip it silently).
        }
        return None;
    }

    let crafting_time = match crafting_time {
        Some(t) => t,
        None => {
            // Missing time entry is suspicious but not fatal; default to 1 s.
            eprintln!(
                "  [parser] no 'Time' entry found in recipe for {:?}; defaulting to 1.0 s",
                item_name
            );
            1.0
        }
    };

    Some(Recipe {
        output,
        output_amount,
        crafting_time,
        ingredients,
    })
}

/// Parse a single `"Name, quantity"` entry.
///
/// We use `rfind(',')` rather than `find(',')` so that item names that happen
/// to contain a comma (unlikely in Factorio, but defensive) are handled
/// gracefully.
fn parse_entry(s: &str) -> Option<(String, f64)> {
    let s = s.trim();
    let comma = s.rfind(',')?;

    let name = s[..comma].trim().to_owned();
    if name.is_empty() {
        return None;
    }

    // The quantity portion may contain trailing wiki markup such as `}}` or
    // HTML comments; take only the first whitespace-delimited token.
    let qty_raw = s[comma + 1..].trim();
    let qty_token = qty_raw.split_whitespace().next().unwrap_or(qty_raw);
    let amount: f64 = qty_token.parse().ok()?;

    // Reject obviously bogus amounts.
    if amount < 0.0 || !amount.is_finite() {
        return None;
    }

    Some((name, amount))
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // ---- parse_entry -------------------------------------------------------

    #[test]
    fn entry_simple() {
        assert_eq!(
            parse_entry("Iron plate, 1"),
            Some(("Iron plate".into(), 1.0))
        );
    }

    #[test]
    fn entry_decimal() {
        assert_eq!(parse_entry("Time, 3.2"), Some(("Time".into(), 3.2)));
    }

    #[test]
    fn entry_large_amount() {
        assert_eq!(
            parse_entry("Petroleum gas, 20"),
            Some(("Petroleum gas".into(), 20.0))
        );
    }

    #[test]
    fn entry_with_trailing_whitespace() {
        assert_eq!(
            parse_entry("  Copper cable , 3  "),
            Some(("Copper cable".into(), 3.0))
        );
    }

    #[test]
    fn entry_missing_comma() {
        assert_eq!(parse_entry("Iron plate"), None);
    }

    #[test]
    fn entry_non_numeric_amount() {
        assert_eq!(parse_entry("Iron plate, lots"), None);
    }

    // ---- parse_recipe_str --------------------------------------------------

    #[test]
    fn recipe_single_ingredient() {
        let r = parse_recipe_str("Iron plate", "Time, 3.2 + Iron ore, 1").unwrap();
        assert_eq!(r.crafting_time, 3.2);
        assert_eq!(r.output, "Iron plate");
        assert_eq!(r.output_amount, 1.0);
        assert_eq!(r.ingredients.len(), 1);
        assert_eq!(r.ingredients[0].name, "Iron ore");
        assert_eq!(r.ingredients[0].amount, 1.0);
    }

    #[test]
    fn recipe_multi_ingredient() {
        let r = parse_recipe_str(
            "Electronic circuit",
            "Time, 0.5 + Copper cable, 3 + Iron plate, 1",
        )
        .unwrap();
        assert_eq!(r.crafting_time, 0.5);
        assert_eq!(r.ingredients.len(), 2);
        assert_eq!(r.ingredients[0].name, "Copper cable");
        assert_eq!(r.ingredients[1].name, "Iron plate");
    }

    #[test]
    fn recipe_with_explicit_output() {
        // Plastic bar yields 2 per craft.
        let r = parse_recipe_str(
            "Plastic bar",
            "Time, 1 + Coal, 1 + Petroleum gas, 20 = Plastic bar, 2",
        )
        .unwrap();
        assert_eq!(r.output, "Plastic bar");
        assert_eq!(r.output_amount, 2.0);
        assert_eq!(r.crafting_time, 1.0);
        assert_eq!(r.ingredients.len(), 2);
    }

    #[test]
    fn recipe_no_ingredients_returns_none() {
        // A recipe with only a Time entry and no real ingredients should be
        // rejected.
        assert!(parse_recipe_str("Foo", "Time, 1.0").is_none());
    }

    // ---- parse_recipe (full wikitext) --------------------------------------

    #[test]
    fn full_wikitext_iron_plate() {
        let wikitext = r#"{{Infobox
|prototype-type = item
|internal-name = iron-plate
|category = Intermediate products
|recipe = Time, 3.2 + Iron ore, 1
|stack-size = 100
}}"#;
        let r = parse_recipe("Iron plate", wikitext).unwrap();
        assert_eq!(r.crafting_time, 3.2);
        assert_eq!(r.ingredients[0].name, "Iron ore");
    }

    #[test]
    fn full_wikitext_no_recipe_field() {
        let wikitext = r#"{{Infobox
|prototype-type = fluid
|internal-name = petroleum-gas
|category = Intermediate products
|producers = Oil refinery
}}"#;
        // Petroleum gas has no |recipe field – it is a refinery byproduct.
        assert!(parse_recipe("Petroleum gas", wikitext).is_none());
    }

    #[test]
    fn full_wikitext_plastic_bar_with_output() {
        let wikitext = r#"{{Infobox
|prototype-type = item
|internal-name = plastic-bar
|category = Intermediate products
|recipe = Time, 1 + Coal, 1 + Petroleum gas, 20 = Plastic bar, 2
}}"#;
        let r = parse_recipe("Plastic bar", wikitext).unwrap();
        assert_eq!(r.output_amount, 2.0);
    }

    // ---- field extractors --------------------------------------------------

    #[test]
    fn extract_internal_name() {
        let wt = "{{Infobox\n|internal-name = iron-plate\n|foo = bar\n}}";
        assert_eq!(parse_internal_name(wt).as_deref(), Some("iron-plate"));
    }

    #[test]
    fn extract_prototype_type() {
        let wt = "{{Infobox\n|prototype-type = fluid\n}}";
        assert_eq!(parse_prototype_type(wt).as_deref(), Some("fluid"));
    }

    #[test]
    fn extract_category() {
        let wt = "{{Infobox\n|category = Intermediate products\n}}";
        assert_eq!(parse_category(wt).as_deref(), Some("Intermediate products"));
    }

    #[test]
    fn missing_fields_return_none() {
        let wt = "{{Infobox\n|foo = bar\n}}";
        assert!(parse_internal_name(wt).is_none());
        assert!(parse_prototype_type(wt).is_none());
        assert!(parse_category(wt).is_none());
        assert!(parse_recipe("anything", wt).is_none());
    }
}
