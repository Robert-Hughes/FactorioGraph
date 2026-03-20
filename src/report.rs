use crate::db::Database;
use std::fs::File;
use std::io::Write;

pub fn generate_html_report(db: &Database, file_path: &str) -> anyhow::Result<()> {
    let mut file = File::create(file_path)?;

    let total_recipes: usize = db.recipes.values().map(Vec::len).sum();
    let raw_count = db.items.keys().filter(|n| db.is_raw_resource(n)).count();
    let fluid_count = db.items.values().filter(|i| i.is_fluid()).count();

    writeln!(file, "<!DOCTYPE html>")?;
    writeln!(file, "<html lang=\"en\">")?;
    writeln!(file, "<head>")?;
    writeln!(file, "    <meta charset=\"UTF-8\">")?;
    writeln!(file, "    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">")?;
    writeln!(file, "    <title>Factorio Recipe Report</title>")?;
    writeln!(file, "    <style>")?;
    writeln!(file, "        body {{ font-family: 'Segoe UI', Tahoma, Geneva, Verdana, sans-serif; line-height: 1.6; color: #333; max-width: 1200px; margin: 0 auto; padding: 20px; background-color: #f4f4f9; }}")?;
    writeln!(file, "        h1, h2, h3 {{ color: #2c3e50; border-bottom: 2px solid #e77e23; padding-bottom: 10px; }}")?;
    writeln!(file, "        .summary {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); gap: 20px; margin-bottom: 40px; }}")?;
    writeln!(file, "        .stat-card {{ background: #fff; padding: 20px; border-radius: 8px; box-shadow: 0 2px 5px rgba(0,0,0,0.1); text-align: center; }}")?;
    writeln!(file, "        .stat-card .value {{ font-size: 2em; font-weight: bold; color: #e77e23; }}")?;
    writeln!(file, "        .stat-card .label {{ color: #7f8c8d; text-transform: uppercase; font-size: 0.9em; }}")?;
    writeln!(file, "        table {{ width: 100%; border-collapse: collapse; margin-bottom: 40px; background: #fff; box-shadow: 0 2px 5px rgba(0,0,0,0.1); border-radius: 8px; overflow: hidden; }}")?;
    writeln!(file, "        th, td {{ padding: 12px 15px; text-align: left; border-bottom: 1px solid #eee; }}")?;
    writeln!(file, "        th {{ background-color: #2c3e50; color: #fff; }}")?;
    writeln!(file, "        tr:hover {{ background-color: #f9f9f9; }}")?;
    writeln!(file, "        .badge {{ display: inline-block; padding: 2px 8px; border-radius: 4px; font-size: 0.85em; font-weight: bold; }}")?;
    writeln!(file, "        .badge-fluid {{ background-color: #3498db; color: #fff; }}")?;
    writeln!(file, "        .badge-item {{ background-color: #95a5a6; color: #fff; }}")?;
    writeln!(file, "        .recipe-list {{ list-style: none; padding: 0; margin: 0; }}")?;
    writeln!(file, "        .recipe-item {{ margin-bottom: 5px; font-size: 0.9em; }}")?;
    writeln!(file, "        .ingredient {{ color: #555; }}")?;
    writeln!(file, "        .item-icon {{ width: 32px; height: 32px; vertical-align: middle; object-fit: contain; }}")?;
    writeln!(file, "        .missing {{ background: #fff3cd; padding: 20px; border-left: 5px solid #ffc107; border-radius: 4px; }}")?;
    writeln!(file, "    </style>")?;
    writeln!(file, "</head>")?;
    writeln!(file, "<body>")?;
    writeln!(file, "    <h1>Factorio Recipe Report</h1>")?;

    writeln!(file, "    <div class=\"summary\">")?;
    writeln!(file, "        <div class=\"stat-card\"><div class=\"value\">{}</div><div class=\"label\">Items Tracked</div></div>", db.items.len())?;
    writeln!(file, "        <div class=\"stat-card\"><div class=\"value\">{}</div><div class=\"label\">Fluids</div></div>", fluid_count)?;
    writeln!(file, "        <div class=\"stat-card\"><div class=\"value\">{}</div><div class=\"label\">Raw Resources</div></div>", raw_count)?;
    writeln!(file, "        <div class=\"stat-card\"><div class=\"value\">{}</div><div class=\"label\">Total Recipes</div></div>", total_recipes)?;
    writeln!(file, "    </div>")?;

    writeln!(file, "    <h2>Items & Recipes</h2>")?;
    writeln!(file, "    <table>")?;
    writeln!(file, "        <thead><tr><th>Icon</th><th>Name</th><th>Type</th><th>Internal Name</th><th>Recipes</th></tr></thead>")?;
    writeln!(file, "        <tbody>")?;

    let mut item_names: Vec<&String> = db.items.keys().collect();
    item_names.sort();

    for name in item_names {
        let item = &db.items[name];
        let recipes = db.recipes.get(name);
        let type_class = if item.is_fluid() { "badge-fluid" } else { "badge-item" };
        let type_label = item.prototype_type.as_deref().unwrap_or("unknown");

        writeln!(file, "        <tr>")?;
        
        // Icon column
        writeln!(file, "            <td style=\"text-align: center;\">")?;
        if let Some(ref icon_file) = item.image {
            writeln!(file, "                <img src=\"icons/{}\" alt=\"{}\" class=\"item-icon\">", icon_file, name)?;
        } else {
            writeln!(file, "                <span style=\"color: #ccc; font-size: 0.8em;\">No Icon</span>")?;
        }
        writeln!(file, "            </td>")?;

        writeln!(file, "            <td><strong>{}</strong></td>", name)?;
        writeln!(file, "            <td><span class=\"badge {}\">{}</span></td>", type_class, type_label)?;
        writeln!(file, "            <td><code>{}</code></td>", item.internal_name.as_deref().unwrap_or("-"))?;
        writeln!(file, "            <td>")?;

        if let Some(r_list) = recipes {
            writeln!(file, "                <ul class=\"recipe-list\">")?;
            for r in r_list {
                let ingredients = r.ingredients.iter()
                    .map(|ing| format!("{} ×{}", ing.name, ing.amount))
                    .collect::<Vec<_>>()
                    .join(", ");
                writeln!(file, "                    <li class=\"recipe-item\"><strong>{}s:</strong> <span class=\"ingredient\">{}</span> → {} ×{}</li>", 
                    r.crafting_time, ingredients, r.output, r.output_amount)?;
            }
            writeln!(file, "                </ul>")?;
        } else {
            writeln!(file, "                <em>Raw Resource</em>")?;
        }

        writeln!(file, "            </td>")?;
        writeln!(file, "        </tr>")?;
    }

    writeln!(file, "        </tbody>")?;
    writeln!(file, "    </table>")?;

    let missing = db.missing_items();
    if !missing.is_empty() {
        writeln!(file, "    <div class=\"missing\">")?;
        writeln!(file, "        <h3>Missing Dependencies ({})</h3>", missing.len())?;
        writeln!(file, "        <p>The following items are used as ingredients but were not found in the scraped categories (typically buildings or machines):</p>")?;
        writeln!(file, "        <p>{}</p>", missing.join(", "))?;
        writeln!(file, "    </div>")?;
    }

    writeln!(file, "    <footer><p style=\"text-align: center; color: #999; margin-top: 50px;\">Generated on {}</p></footer>", 
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"))?;
    writeln!(file, "</body>")?;
    writeln!(file, "</html>")?;

    Ok(())
}
