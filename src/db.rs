use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Core data types
// ---------------------------------------------------------------------------

/// A single ingredient (input) used in a recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ingredient {
    /// Wiki display name, e.g. "Copper cable"
    pub name: String,
    /// How many units are consumed per craft
    pub amount: f64,
}

/// One crafting recipe as parsed from the wiki infobox.
///
/// A single item may have more than one recipe (e.g. the base recipe plus
/// Space-Age alternative recipes), so `Database::recipes` maps each output
/// name to a `Vec<Recipe>`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recipe {
    /// List of products produced by this recipe.
    pub outputs: Vec<Ingredient>,
    /// Crafting time in seconds
    pub crafting_time: f64,
    /// Consumed ingredients (never includes the synthetic "Time" entry)
    pub ingredients: Vec<Ingredient>,
    /// Wiki page that defined this recipe.
    #[serde(default)]
    pub source_page: Option<String>,
    /// `true` if this recipe comes from Space Age content.
    #[serde(default)]
    pub space_age: bool,
}

impl Recipe {
    /// Returns `true` when every ingredient of this recipe is itself a raw
    /// resource (i.e. it has no recipe in the provided database).
    pub fn is_primitive(&self, db: &Database) -> bool {
        self.ingredients
            .iter()
            .all(|ing| !db.recipes.contains_key(&ing.name))
    }
}

impl std::fmt::Display for Recipe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inputs = self
            .ingredients
            .iter()
            .map(|i| {
                if i.amount == i.amount.floor() {
                    format!("{} ×{}", i.name, i.amount as u64)
                } else {
                    format!("{} ×{}", i.name, i.amount)
                }
            })
            .collect::<Vec<_>>()
            .join(", ");

        let outputs_str = self
            .outputs
            .iter()
            .map(|i| {
                if i.amount == 1.0 {
                    i.name.clone()
                } else if i.amount == i.amount.floor() {
                    format!("{} ×{}", i.name, i.amount as u64)
                } else {
                    format!("{} ×{}", i.name, i.amount)
                }
            })
            .collect::<Vec<_>>()
            .join(" + ");

        write!(f, "[{:.1}s] {} → {}", self.crafting_time, inputs, outputs_str)
    }
}

// ---------------------------------------------------------------------------

/// Metadata for one item or fluid pulled from its wiki Infobox page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    /// Wiki display name (the page title), e.g. "Iron plate"
    pub name: String,
    /// Factorio prototype internal name, e.g. "iron-plate" (may be absent for
    /// process/byproduct pages)
    pub internal_name: Option<String>,
    /// Prototype type string from the infobox, e.g. "item" or "fluid"
    pub prototype_type: Option<String>,
    /// Category string from the infobox, e.g. "Intermediate products"
    pub category: Option<String>,
    /// Filename of the icon, e.g. "Iron plate.png"
    pub image: Option<String>,
    /// `true` if this item/fluid is only available in the Space Age expansion.
    pub space_age: bool,
}

impl Item {
    pub fn is_fluid(&self) -> bool {
        self.prototype_type
            .as_deref()
            .map(|t| t.eq_ignore_ascii_case("fluid"))
            .unwrap_or(false)
    }
}

// ---------------------------------------------------------------------------
// Database
// ---------------------------------------------------------------------------

/// The in-memory store for all scraped Factorio recipe data.
///
/// After construction the two maps form a bipartite graph:
/// - `items`   – every node (item or fluid) keyed by its wiki display name
/// - `recipes` – all known ways to produce a node, keyed by output display name
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Database {
    /// Every item/fluid we know about, keyed by wiki display name.
    pub items: HashMap<String, Item>,
    /// Recipes indexed by their *output* item's wiki display name.
    /// A `Vec` is used because some outputs can be made by multiple processes.
    pub recipes: HashMap<String, Vec<Recipe>>,
}

impl Database {
    pub fn new() -> Self {
        Self::default()
    }

    // -----------------------------------------------------------------------
    // Mutation helpers
    // -----------------------------------------------------------------------

    pub fn add_item(&mut self, item: Item) {
        self.items.insert(item.name.clone(), item);
    }

    /// Add a recipe. Duplicate recipes (same output + same ingredients) are
    /// silently ignored.
    pub fn add_recipe(&mut self, recipe: Recipe) {
        for output_item in &recipe.outputs {
            let bucket = self.recipes.entry(output_item.name.clone()).or_default();

            // Deduplicate: same crafting time + same ingredient set == same recipe.
            let already_present = bucket.iter().any(|r| {
                r.crafting_time == recipe.crafting_time
                    && r.outputs == recipe.outputs
                    && r.ingredients == recipe.ingredients
            });

            if !already_present {
                bucket.push(recipe.clone());
            }
        }
    }

    // -----------------------------------------------------------------------
    // Query helpers
    // -----------------------------------------------------------------------

    /// All recipes that produce `item_name`, or an empty slice.
    pub fn recipes_for(&self, item_name: &str) -> &[Recipe] {
        self.recipes
            .get(item_name)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// `true` when the item exists but has no crafting recipe (e.g. raw ores,
    /// water, or crude oil that are obtained directly from the environment).
    pub fn is_raw_resource(&self, item_name: &str) -> bool {
        self.items.contains_key(item_name) && !self.recipes.contains_key(item_name)
    }

    /// Returns all items that are used as ingredients but do NOT appear in
    /// `self.items` – these are implied nodes that weren't in the scraped
    /// category (e.g. buildings listed as ingredients in exotic recipes).
    pub fn missing_items(&self) -> Vec<String> {
        let mut missing: Vec<String> = self
            .recipes
            .values()
            .flat_map(|bucket| bucket.iter())
            .flat_map(|r| r.ingredients.iter())
            .map(|i| i.name.clone())
            .filter(|name| !self.items.contains_key(name))
            .collect();

        missing.sort();
        missing.dedup();
        missing
    }

    /// Collect all raw resources that are (transitively) needed to craft
    /// `item_name` using the *first* available recipe for each intermediate.
    /// Returns `None` if the item is not in the database.
    pub fn raw_ingredients_for(&self, item_name: &str) -> Option<HashMap<String, f64>> {
        if !self.items.contains_key(item_name) {
            return None;
        }
        let mut totals: HashMap<String, f64> = HashMap::new();
        let mut visited = std::collections::HashSet::new();
        self.collect_raw(item_name, 1.0, &mut totals, &mut visited);
        Some(totals)
    }

    fn collect_raw(
        &self,
        item_name: &str,
        multiplier: f64,
        totals: &mut HashMap<String, f64>,
        visited: &mut std::collections::HashSet<String>,
    ) {
        // Simple cycle detection: if we hit a node already in our current
        // recursion path, treat it as a leaf (raw) for the purposes of this
        // summary rather than recursing infinitely.
        if visited.contains(item_name) {
            *totals.entry(format!("{item_name} (cycle)")).or_default() += multiplier;
            return;
        }

        match self.recipes.get(item_name).and_then(|v| v.first()) {
            None => {
                // This is a raw resource (leaf node in the graph).
                *totals.entry(item_name.to_owned()).or_default() += multiplier;
            }
            Some(recipe) => {
                visited.insert(item_name.to_owned());
                // Find the specific output amount for this item in the multi-output recipe
                let output_amount = recipe.outputs.iter()
                    .find(|o| o.name == item_name)
                    .map(|o| o.amount)
                    .unwrap_or(1.0);
                
                let scale = multiplier / output_amount;
                for ing in &recipe.ingredients {
                    self.collect_raw(&ing.name, ing.amount * scale, totals, visited);
                }
                visited.remove(item_name);
            }
        }
    }

    /// Calculate the "tier" (depth) of every item in the database.
    /// Tier 0: Raw resources (no recipes).
    /// Tier N: 1 + max(tier of ingredients).
    pub fn calculate_tiers(&self) -> HashMap<String, usize> {
        let mut tiers = HashMap::new();
        let mut visiting = std::collections::HashSet::new();

        for name in self.items.keys() {
            self.get_tier_recursive(name, &mut tiers, &mut visiting);
        }
        tiers
    }

    fn get_tier_recursive(
        &self,
        name: &str,
        tiers: &mut HashMap<String, usize>,
        visiting: &mut std::collections::HashSet<String>,
    ) -> usize {
        if let Some(&t) = tiers.get(name) {
            return t;
        }

        // If we hit a cycle, treat it as tier 0 for the purpose of breaking the loop
        if visiting.contains(name) {
            return 0;
        }

        visiting.insert(name.to_owned());

        let tier = match self.recipes.get(name).and_then(|v| v.first()) {
            None => 0, // Raw resource
            Some(recipe) => {
                let mut max_child_tier = 0;
                for ing in &recipe.ingredients {
                    // Only consider ingredients that actually exist in our item list
                    if self.items.contains_key(&ing.name) {
                        let t = self.get_tier_recursive(&ing.name, tiers, visiting);
                        if t >= max_child_tier {
                            max_child_tier = t + 1;
                        }
                    }
                }
                max_child_tier
            }
        };

        visiting.remove(name);
        tiers.insert(name.to_owned(), tier);
        tier
    }

    // -----------------------------------------------------------------------
    // Reporting
    // -----------------------------------------------------------------------

    pub fn print_summary(&self) {
        let total_recipes: usize = self.recipes.values().map(Vec::len).sum();
        let raw_count = self
            .items
            .keys()
            .filter(|n| self.is_raw_resource(n))
            .count();
        let fluid_count = self.items.values().filter(|i| i.is_fluid()).count();

        println!("╔══════════════════════════════════════════════╗");
        println!("║        Factorio Recipe Database              ║");
        println!("╠══════════════════════════════════════════════╣");
        println!(
            "║  Items / fluids tracked : {:>6}             ║",
            self.items.len()
        );
        println!(
            "║  Of which fluids        : {:>6}             ║",
            fluid_count
        );
        println!("║  Items without recipes  : {:>6}  (raw)      ║", raw_count);
        println!(
            "║  Items with ≥1 recipe   : {:>6}             ║",
            self.recipes.len()
        );
        println!(
            "║  Total recipe entries   : {:>6}             ║",
            total_recipes
        );
        println!("╚══════════════════════════════════════════════╝");
        println!();

        // --- Sample: first 12 recipes in alphabetical order -----------------
        println!("── Sample recipes (alphabetical) ───────────────");
        let mut sorted_keys: Vec<&String> = self.recipes.keys().collect();
        sorted_keys.sort();
        for key in sorted_keys.iter().take(12) {
            for recipe in &self.recipes[*key] {
                println!("  {recipe}");
            }
        }
        println!();

        // --- Raw resources ---------------------------------------------------
        println!("── Raw resources (no recipe) ────────────────────");
        let mut raws: Vec<&String> = self
            .items
            .keys()
            .filter(|n| self.is_raw_resource(n))
            .collect();
        raws.sort();
        println!(
            "  {}",
            raws.iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        println!();

        // --- Deep-dive example: raw ingredients for Processing unit ----------
        let probe = "Processing unit";
        if let Some(raw_map) = self.raw_ingredients_for(probe) {
            println!("── Raw inputs to craft one '{probe}' ─────────────");
            let mut entries: Vec<(&String, &f64)> = raw_map.iter().collect();
            entries.sort_by(|a, b| b.1.partial_cmp(a.1).unwrap_or(std::cmp::Ordering::Equal));
            for (name, qty) in entries {
                println!("  {qty:>8.3}  {name}");
            }
            println!();
        }
    }
}
