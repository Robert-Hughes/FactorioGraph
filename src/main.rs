//! Factorio recipe fetcher – entry point.

mod db;
mod parser;
mod wiki;
mod report;

use db::{Database, Item};
use wiki::WikiClient;
use std::path::Path;
use std::fs;

/// Categories to scrape.
const CATEGORIES: &[&str] = &[
    "Category:Intermediate_products",
    "Category:Logistics",
    "Category:Production",
    "Category:Combat",
    "Category:Equipment",
    "Category:Tool",
    "Category:Capsule",
];
const CACHE_FILE: &str = "factorio_db.json";
const REPORT_FILE: &str = "report.html";
const ICONS_DIR: &str = "icons";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let force_refresh = args.iter().any(|arg| arg == "--refresh");
    let base_only = args.iter().any(|arg| arg == "--base-only");

    println!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
    println!("  Factorio Recipe Fetcher");
    println!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
    println!();

    let mut db: Database;

    if !force_refresh && Path::new(CACHE_FILE).exists() {
        println!("▶ Loading database from local cache ({}) …", CACHE_FILE);
        let cache_content = fs::read_to_string(CACHE_FILE)?;
        db = serde_json::from_str(&cache_content)?;
        println!("  Successfully loaded {} items and {} recipes.", db.items.len(), db.recipes.len());
        println!();
    } else {
        if force_refresh {
            println!("▶ Refresh requested – re-fetching data from wiki …");
        } else {
            println!("▶ No cache found – fetching data from wiki …");
        }
        db = fetch_from_wiki().await?;
        
        println!("▶ Saving database to cache …");
        let json = serde_json::to_string_pretty(&db)?;
        fs::write(CACHE_FILE, json)?;
        println!("  Saved to {}.", CACHE_FILE);
        println!();
    }

    if base_only {
        println!("▶ Filtering to base-game items only …");
        let sa_items: std::collections::HashSet<String> = db.items.values()
            .filter(|i| i.space_age)
            .map(|i| i.name.clone())
            .collect();
        
        for name in &sa_items {
            db.items.remove(name);
        }
        
        // Remove recipes for SA items, and recipes that depend on SA items
        db.recipes.retain(|output_name, recipes| {
            if sa_items.contains(output_name) {
                return false;
            }
            
            // Filter individual recipes for base-game items
            recipes.retain(|recipe| {
                recipe.ingredients.iter().all(|ing| !sa_items.contains(&ing.name))
            });
            
            // Keep the item entry only if it still has at least one valid recipe
            !recipes.is_empty()
        });

        println!("  Removed {} Space Age item(s) and their specific recipes.", sa_items.len());
        println!();
    }

    // Results
    db.print_summary();

    println!("▶ Generating HTML report …");
    report::generate_html_report(&db, REPORT_FILE)?;
    println!("  Report generated: {}", REPORT_FILE);
    println!();

    Ok(())
}

async fn fetch_from_wiki() -> anyhow::Result<Database> {
    let client = WikiClient::new();
    let mut db = Database::new();

    // Ensure icons directory exists
    if !Path::new(ICONS_DIR).exists() {
        fs::create_dir_all(ICONS_DIR)?;
    }

    // -----------------------------------------------------------------------
    // Step 1 – Discover all item names from the wiki categories.
    // -----------------------------------------------------------------------
    println!("▶ Step 1/3 – Discovering items from wiki categories …");

    let mut all_item_names: Vec<String> = Vec::new();

    for &category in CATEGORIES {
        println!("  Querying {category} …");
        let members = client
            .get_category_members(category)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to fetch {category}: {e}"))?;

        println!("  → found {} item(s)", members.len());
        all_item_names.extend(members);
    }

    // Deduplicate in case the same item appears in multiple categories.
    all_item_names.sort();
    all_item_names.dedup();

    println!("  Total unique items to process: {}", all_item_names.len());
    println!();

    // -----------------------------------------------------------------------
    // Step 2 – Fetch all Infobox wikitext pages in batches.
    // -----------------------------------------------------------------------
    println!("▶ Step 2/3 – Fetching Infobox wikitext pages …");

    let item_refs: Vec<&str> = all_item_names.iter().map(String::as_str).collect();
    let wikitexts = client
        .get_infobox_wikitexts(&item_refs)
        .await
        .map_err(|e| anyhow::anyhow!("Failed to fetch infoboxes: {e}"))?;

    println!(
        "  Successfully retrieved {} infobox page(s)",
        wikitexts.len()
    );

    let missing_infobox_count = all_item_names
        .iter()
        .filter(|n| !wikitexts.contains_key(n.as_str()))
        .count();

    if missing_infobox_count > 0 {
        println!(
            "  ⚠  {missing_infobox_count} item(s) had no corresponding Infobox page on the wiki \
             (these will be tracked as name-only entries)"
        );
    }
    println!();

    // -----------------------------------------------------------------------
    // Step 3 – Parse every infobox, download icons, and populate the database.
    // -----------------------------------------------------------------------
    println!("▶ Step 3/3 – Parsing infoboxes and downloading icons …");

    for item_name in &all_item_names {
        match wikitexts.get(item_name.as_str()) {
            None => {
                db.add_item(Item {
                    name: item_name.clone(),
                    internal_name: None,
                    prototype_type: None,
                    category: None,
                    image: None,
                    space_age: false,
                });
            }

            Some(wikitext) => {
                let internal_name = parser::parse_internal_name(wikitext);
                let prototype_type = parser::parse_prototype_type(wikitext);
                let category = parser::parse_category(wikitext);
                let space_age = parser::parse_space_age(wikitext);
                
                // Determine icon filename:
                // We PREFER "Item name.png" because that is the official game icon on the wiki.
                // The |image= field often points to a 3D entity render instead.
                let mut image_filename = format!("{}.png", item_name);
                
                let dest_path = Path::new(ICONS_DIR).join(&image_filename);
                if !dest_path.exists() {
                    // 1. Try "Item name.png"
                    if let Ok(Some(url)) = client.get_image_url(&image_filename).await {
                        println!("  Downloading icon for {} …", item_name);
                        let _ = client.download_image(&url, &dest_path).await;
                    } else {
                        // 2. Fall back to the |image= field if provided
                        if let Some(wikitext_image) = parser::parse_image(wikitext) {
                            let f = if !wikitext_image.contains('.') {
                                format!("{}.png", wikitext_image)
                            } else {
                                wikitext_image
                            };
                            
                            let alt_path = Path::new(ICONS_DIR).join(&f);
                            if !alt_path.exists() {
                                if let Ok(Some(url)) = client.get_image_url(&f).await {
                                    println!("  Downloading alternate image for {} …", item_name);
                                    let _ = client.download_image(&url, &alt_path).await;
                                }
                            }
                            image_filename = f;
                        }
                    }
                }

                db.add_item(Item {
                    name: item_name.clone(),
                    internal_name,
                    prototype_type,
                    category,
                    image: Some(image_filename),
                    space_age,
                });

                if let Some(recipe) = parser::parse_recipe(item_name, wikitext) {
                    db.add_recipe(recipe);
                }
            }
        }
    }

    Ok(db)
}
