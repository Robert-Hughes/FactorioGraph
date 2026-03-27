use crate::db::Database;
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::collections::HashSet;

pub fn generate_html_report(db: &Database, file_path: &str) -> anyhow::Result<()> {
    let mut file = File::create(file_path)?;

    let total_recipes: usize = db.recipes.values().map(Vec::len).sum();
    let raw_count = db.items.keys().filter(|n| db.is_raw_resource(n)).count();
    let fluid_count = db.items.values().filter(|i| i.is_fluid()).count();
    
    // Calculate Tiers for layout
    let tiers = db.calculate_tiers();
    const GRAPH_MAX_TIER: usize = usize::MAX;

    // Prepare Graph Data
    let mut elements = Vec::new();

    // Add Nodes
    for (name, item) in &db.items {
        let icon_path = item.image.as_ref()
            .map(|img| format!("icons/{}", img.replace(' ', "%20")))
            .unwrap_or_else(|| "".to_string());
        let ingredient_count = db
            .recipes_for(name)
            .iter()
            .map(|recipe| recipe.ingredients.len())
            .min()
            .unwrap_or(0);
        let ingredient_bucket = ingredient_count.min(4);
        
        let tier = tiers.get(name).cloned().unwrap_or(0);
        if tier > GRAPH_MAX_TIER {
            continue;
        }
        let radial_level = tier;
        
        elements.push(serde_json::json!({
            "data": {
                "id": name,
                "label": name,
                "image": icon_path,
                "hasImage": !icon_path.is_empty(),
                "ingredientBucket": ingredient_bucket,
                "tier": tier,
                "radialLevel": radial_level
            }
        }));
    }

    // Add Edges
    let mut directed_edges: HashSet<(String, String)> = HashSet::new();
    for (target_name, recipes) in &db.recipes {
        let Some(target_tier) = tiers.get(target_name).copied() else { continue; };
        if target_tier > GRAPH_MAX_TIER || !db.items.contains_key(target_name) { continue; }
        for recipe in recipes {
            for ing in &recipe.ingredients {
                let Some(source_tier) = tiers.get(&ing.name).copied() else { continue; };
                if source_tier <= GRAPH_MAX_TIER && db.items.contains_key(&ing.name) {
                    directed_edges.insert((ing.name.clone(), target_name.clone()));
                }
            }
        }
    }

    let mut consumer_counts: HashMap<String, usize> = HashMap::new();
    for (source, _) in &directed_edges {
        *consumer_counts.entry(source.clone()).or_default() += 1;
    }

    let mut emitted_edges: HashSet<(String, String)> = HashSet::new();
    for (source, target) in &directed_edges {
        if emitted_edges.contains(&(source.clone(), target.clone())) {
            continue;
        }

        let reverse = (target.clone(), source.clone());
        let bidirectional = source != target && directed_edges.contains(&reverse);

        let (edge_source, edge_target) = if bidirectional {
            let source_tier = tiers.get(source).copied().unwrap_or(usize::MAX);
            let target_tier = tiers.get(target).copied().unwrap_or(usize::MAX);
            if source_tier < target_tier || (source_tier == target_tier && source <= target) {
                (source.clone(), target.clone())
            } else {
                (target.clone(), source.clone())
            }
        } else {
            (source.clone(), target.clone())
        };

        emitted_edges.insert((source.clone(), target.clone()));
        if bidirectional {
            emitted_edges.insert(reverse);
        }

        elements.push(serde_json::json!({
            "data": {
                "source": edge_source,
                "target": edge_target,
                "bidirectional": bidirectional
            }
        }));
    }

    let elements_json = serde_json::to_string(&elements)?;
    let consumer_counts_json = serde_json::to_string(&consumer_counts)?;

    writeln!(file, "<!DOCTYPE html>")?;
    writeln!(file, "<html lang=\"en\">")?;
    writeln!(file, "<head>")?;
    writeln!(file, "    <meta charset=\"UTF-8\">")?;
    writeln!(file, "    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">")?;
    writeln!(file, "    <title>Factorio Recipe Report</title>")?;
    writeln!(file, "    <script src=\"https://cdnjs.cloudflare.com/ajax/libs/cytoscape/3.28.1/cytoscape.min.js\"></script>")?;
    writeln!(file, "    <style>")?;
    writeln!(file, "        body {{ font-family: 'Segoe UI', Tahoma, Geneva, Verdana, sans-serif; line-height: 1.6; color: #ddd; max-width: 1600px; margin: 0 auto; padding: 20px; background-color: #1a1a1a; }}")?;
    writeln!(file, "        h1, h2, h3 {{ color: #e77e23; border-bottom: 2px solid #444; padding-bottom: 10px; }}")?;
    writeln!(file, "        .summary {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); gap: 20px; margin-bottom: 40px; }}")?;
    writeln!(file, "        .stat-card {{ background: #262626; padding: 20px; border-radius: 8px; box-shadow: 0 4px 10px rgba(0,0,0,0.3); text-align: center; border: 1px solid #333; }}")?;
    writeln!(file, "        .stat-card .value {{ font-size: 2em; font-weight: bold; color: #ff9f43; }}")?;
    writeln!(file, "        .stat-card .label {{ color: #aaa; text-transform: uppercase; font-size: 0.9em; }}")?;
    
    writeln!(file, "        #graph-container {{ width: 100%; height: 950px; background-color: #222; border: 1px solid #333; border-radius: 8px; margin-bottom: 40px; position: relative; overflow: hidden; }}")?;
    writeln!(file, "        #cy {{ width: 100%; height: 100%; }}")?;
    writeln!(file, "        .graph-controls {{ position: absolute; top: 15px; left: 15px; z-index: 10; background: rgba(38, 38, 38, 0.9); padding: 12px; border-radius: 6px; border: 1px solid #555; box-shadow: 0 2px 10px rgba(0,0,0,0.5); }}")?;
    writeln!(file, "        button {{ background: #e77e23; border: none; color: white; padding: 6px 12px; border-radius: 4px; cursor: pointer; font-size: 0.85em; font-weight: bold; }}")?;
    writeln!(file, "        button:hover {{ background: #d35400; }}")?;

    writeln!(file, "        table {{ width: 100%; border-collapse: collapse; margin-bottom: 40px; background: #262626; box-shadow: 0 4px 10px rgba(0,0,0,0.3); border-radius: 8px; overflow: hidden; border: 1px solid #333; }}")?;
    writeln!(file, "        th, td {{ padding: 12px 15px; text-align: left; border-bottom: 1px solid #333; }}")?;
    writeln!(file, "        th {{ background-color: #333; color: #e77e23; }}")?;
    writeln!(file, "        tr:hover {{ background-color: #2d2d2d; }}")?;
    writeln!(file, "        .badge {{ display: inline-block; padding: 2px 8px; border-radius: 4px; font-size: 0.85em; font-weight: bold; }}")?;
    writeln!(file, "        .badge-fluid {{ background-color: #1d4e89; color: #fff; }}")?;
    writeln!(file, "        .badge-item {{ background-color: #555; color: #fff; }}")?;
    writeln!(file, "        .recipe-list {{ list-style: none; padding: 0; margin: 0; }}")?;
    writeln!(file, "        .recipe-item {{ margin-bottom: 5px; font-size: 0.9em; color: #bbb; }}")?;
    writeln!(file, "        .ingredient {{ color: #888; }}")?;
    writeln!(file, "        .item-icon {{ width: 32px; height: 32px; vertical-align: middle; object-fit: contain; }}")?;
    writeln!(file, "        .missing {{ background: #3d3110; padding: 20px; border-left: 5px solid #ffc107; border-radius: 4px; color: #ddd; }}")?;
    writeln!(file, "        code {{ background-color: #333; padding: 2px 4px; border-radius: 3px; color: #ff9f43; }}")?;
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

    writeln!(file, "    <h2>Visual Recipe Graph</h2>")?;
    writeln!(file, "    <div id=\"graph-container\">")?;
    writeln!(file, "        <div class=\"graph-controls\">")?;
    writeln!(file, "            <button onclick=\"resetGraph()\">Reset View</button>")?;
    writeln!(file, "            <span style=\"font-size: 0.75em; color: #aaa; margin-left: 15px;\">Temporary graph focus removed: showing all tiers.</span>")?;
    writeln!(file, "        </div>")?;
    writeln!(file, "        <div id=\"cy\"></div>")?;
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
        writeln!(file, "            <td style=\"text-align: center; background-color: #222;\">")?;
        if let Some(ref icon_file) = item.image {
            writeln!(file, "                <img src=\"icons/{}\" alt=\"{}\" class=\"item-icon\">", icon_file, name)?;
        } else {
            writeln!(file, "                <span style=\"color: #666; font-size: 0.8em;\">No Icon</span>")?;
        }
        writeln!(file, "            </td>")?;
        writeln!(file, "            <td><strong style=\"color: #fff;\">{}</strong></td>", name)?;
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
                let outputs = r.outputs.iter()
                    .map(|out| format!("{} ×{}", out.name, out.amount))
                    .collect::<Vec<_>>()
                    .join(" + ");
                writeln!(file, "                    <li class=\"recipe-item\"><strong style=\"color: #e77e23;\">{}s:</strong> <span class=\"ingredient\">{}</span> → {}</li>", 
                    r.crafting_time, ingredients, outputs)?;
            }
            writeln!(file, "                </ul>")?;
        } else {
            writeln!(file, "                <em style=\"color: #666;\">Raw Resource</em>")?;
        }
        writeln!(file, "            </td>")?;
        writeln!(file, "        </tr>")?;
    }
    writeln!(file, "        </tbody>")?;
    writeln!(file, "    </table>")?;

    writeln!(file, "    <script>")?;
    writeln!(file, "        const elements = {};", elements_json)?;
    writeln!(file, "        const consumerCounts = new Map(Object.entries({}));", consumer_counts_json)?;
    writeln!(file, "        const NODE_SIZE = 32;")?;
    writeln!(file, "        const ROW_GAP = 150;")?;
    writeln!(file, "        const COLUMN_GAP = 56;")?;
    writeln!(file, "        const byId = new Map(elements.filter(el => el.data && el.data.id).map(el => [el.data.id, el.data]));")?;
    writeln!(file, "        const edgePairs = elements.filter(el => el.data && el.data.source && el.data.target).map(el => [el.data.source, el.data.target]);")?;
    writeln!(file, "")?;
    writeln!(file, "        function buildRings() {{")?;
    writeln!(file, "            const rings = new Map();")?;
    writeln!(file, "            for (const el of elements) {{")?;
    writeln!(file, "                if (!el.data || !el.data.id) continue;")?;
    writeln!(file, "                const level = el.data.radialLevel || 0;")?;
    writeln!(file, "                if (!rings.has(level)) rings.set(level, []);")?;
    writeln!(file, "                rings.get(level).push(el.data.id);")?;
    writeln!(file, "            }}")?;
    writeln!(file, "            for (const nodes of rings.values()) nodes.sort((a, b) => (Number(consumerCounts.get(b) || 0) - Number(consumerCounts.get(a) || 0)) || a.localeCompare(b));")?;
    writeln!(file, "            return new Map([...rings.entries()].sort((a, b) => a[0] - b[0]));")?;
    writeln!(file, "        }}")?;
    writeln!(file, "")?;
    writeln!(file, "        function buildAdjacency() {{")?;
    writeln!(file, "            const neighbors = new Map();")?;
    writeln!(file, "            for (const [source, target] of edgePairs) {{")?;
    writeln!(file, "                if (!neighbors.has(source)) neighbors.set(source, new Set());")?;
    writeln!(file, "                if (!neighbors.has(target)) neighbors.set(target, new Set());")?;
    writeln!(file, "                neighbors.get(source).add(target);")?;
    writeln!(file, "                neighbors.get(target).add(source);")?;
    writeln!(file, "            }}")?;
    writeln!(file, "            return neighbors;")?;
    writeln!(file, "        }}")?;
    writeln!(file, "")?;
    writeln!(file, "        function ringOrderMap(rings) {{")?;
    writeln!(file, "            const order = new Map();")?;
    writeln!(file, "            for (const [level, nodes] of rings.entries()) {{")?;
    writeln!(file, "                const idxMap = new Map();")?;
    writeln!(file, "                nodes.forEach((id, idx) => idxMap.set(id, idx));")?;
    writeln!(file, "                order.set(level, idxMap);")?;
    writeln!(file, "            }}")?;
    writeln!(file, "            return order;")?;
    writeln!(file, "        }}")?;
    writeln!(file, "")?;
    writeln!(file, "        function median(values) {{")?;
    writeln!(file, "            if (!values.length) return null;")?;
    writeln!(file, "            const sorted = [...values].sort((a, b) => a - b);")?;
    writeln!(file, "            const mid = Math.floor(sorted.length / 2);")?;
    writeln!(file, "            return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;")?;
    writeln!(file, "        }}")?;
    writeln!(file, "")?;
    writeln!(file, "        function reorderRing(rings, neighbors, level, referenceLevels) {{")?;
    writeln!(file, "            const nodes = rings.get(level);")?;
    writeln!(file, "            if (!nodes || nodes.length < 3) return;")?;
    writeln!(file, "            const order = ringOrderMap(rings);")?;
    writeln!(file, "            const scored = nodes.map((id, idx) => {{")?;
    writeln!(file, "                const refs = [];")?;
    writeln!(file, "                const linked = neighbors.get(id) || new Set();")?;
    writeln!(file, "                for (const other of linked) {{")?;
    writeln!(file, "                    const otherData = byId.get(other);")?;
    writeln!(file, "                    if (!otherData || !referenceLevels.includes(otherData.radialLevel || 0)) continue;")?;
    writeln!(file, "                    const refOrder = order.get(otherData.radialLevel || 0);")?;
    writeln!(file, "                    if (refOrder && refOrder.has(other)) refs.push(refOrder.get(other));")?;
    writeln!(file, "                }}")?;
    writeln!(file, "                const target = median(refs);")?;
    writeln!(file, "                return {{ id, target: target === null ? idx : target, fallback: idx }};")?;
    writeln!(file, "            }});")?;
    writeln!(file, "            scored.sort((a, b) => a.target - b.target || a.fallback - b.fallback || a.id.localeCompare(b.id));")?;
    writeln!(file, "            rings.set(level, scored.map(item => item.id));")?;
    writeln!(file, "        }}")?;
    writeln!(file, "")?;
    writeln!(file, "        function countCrossingsBetween(rings, innerLevel, outerLevel) {{")?;
    writeln!(file, "            const innerOrder = ringOrderMap(rings).get(innerLevel);")?;
    writeln!(file, "            const outerOrder = ringOrderMap(rings).get(outerLevel);")?;
    writeln!(file, "            if (!innerOrder || !outerOrder) return 0;")?;
    writeln!(file, "            const layerEdges = [];")?;
    writeln!(file, "            for (const [source, target] of edgePairs) {{")?;
    writeln!(file, "                const s = byId.get(source);")?;
    writeln!(file, "                const t = byId.get(target);")?;
    writeln!(file, "                if (!s || !t) continue;")?;
    writeln!(file, "                const sLevel = s.radialLevel || 0;")?;
    writeln!(file, "                const tLevel = t.radialLevel || 0;")?;
    writeln!(file, "                if (sLevel === innerLevel && tLevel === outerLevel) layerEdges.push([innerOrder.get(source), outerOrder.get(target)]);")?;
    writeln!(file, "                if (tLevel === innerLevel && sLevel === outerLevel) layerEdges.push([innerOrder.get(target), outerOrder.get(source)]);")?;
    writeln!(file, "            }}")?;
    writeln!(file, "            let crossings = 0;")?;
    writeln!(file, "            for (let i = 0; i < layerEdges.length; i++) {{")?;
    writeln!(file, "                for (let j = i + 1; j < layerEdges.length; j++) {{")?;
    writeln!(file, "                    const [a1, b1] = layerEdges[i];")?;
    writeln!(file, "                    const [a2, b2] = layerEdges[j];")?;
    writeln!(file, "                    if ((a1 - a2) * (b1 - b2) < 0) crossings++;")?;
    writeln!(file, "                }}")?;
    writeln!(file, "            }}")?;
    writeln!(file, "            return crossings;")?;
    writeln!(file, "        }}")?;
    writeln!(file, "")?;
    writeln!(file, "        function totalCrossings(rings) {{")?;
    writeln!(file, "            const levels = [...rings.keys()].sort((a, b) => a - b);")?;
    writeln!(file, "            let total = 0;")?;
    writeln!(file, "            for (let i = 0; i < levels.length - 1; i++) total += countCrossingsBetween(rings, levels[i], levels[i + 1]);")?;
    writeln!(file, "            return total;")?;
    writeln!(file, "        }}")?;
    writeln!(file, "")?;
    writeln!(file, "        function improveRingBySwaps(rings, level) {{")?;
    writeln!(file, "            const nodes = rings.get(level);")?;
    writeln!(file, "            if (!nodes || nodes.length < 3) return;")?;
    writeln!(file, "            let improved = true;")?;
    writeln!(file, "            while (improved) {{")?;
    writeln!(file, "                improved = false;")?;
    writeln!(file, "                for (let i = 0; i < nodes.length - 1; i++) {{")?;
    writeln!(file, "                    const before = totalCrossings(rings);")?;
    writeln!(file, "                    [nodes[i], nodes[i + 1]] = [nodes[i + 1], nodes[i]];")?;
    writeln!(file, "                    const after = totalCrossings(rings);")?;
    writeln!(file, "                    if (after < before) {{ improved = true; }} else {{ [nodes[i], nodes[i + 1]] = [nodes[i + 1], nodes[i]]; }}")?;
    writeln!(file, "                }}")?;
    writeln!(file, "            }}")?;
    writeln!(file, "        }}")?;
    writeln!(file, "")?;
    writeln!(file, "        function optimiseRingOrdering() {{")?;
    writeln!(file, "            const rings = buildRings();")?;
    writeln!(file, "            const neighbors = buildAdjacency();")?;
    writeln!(file, "            const levels = [...rings.keys()].sort((a, b) => a - b);")?;
    writeln!(file, "            for (let pass = 0; pass < 6; pass++) {{")?;
    writeln!(file, "                for (let i = 1; i < levels.length; i++) reorderRing(rings, neighbors, levels[i], [levels[i - 1]]);")?;
    writeln!(file, "                for (let i = levels.length - 2; i >= 0; i--) reorderRing(rings, neighbors, levels[i], [levels[i + 1]]);")?;
    writeln!(file, "                for (const level of levels) improveRingBySwaps(rings, level);")?;
    writeln!(file, "            }}")?;
    writeln!(file, "            for (const level of levels) {{")?;
    writeln!(file, "                const nodes = rings.get(level);")?;
    writeln!(file, "                if (!nodes) continue;")?;
    writeln!(file, "                const ranked = nodes.map((id, idx) => ({{ id, idx, consumers: Number(consumerCounts.get(id) || 0) }}));")?;
    writeln!(file, "                ranked.sort((a, b) => b.consumers - a.consumers || a.idx - b.idx || a.id.localeCompare(b.id));")?;
    writeln!(file, "                rings.set(level, ranked.map(item => item.id));")?;
    writeln!(file, "            }}")?;
    writeln!(file, "            return rings;")?;
    writeln!(file, "        }}")?;
    writeln!(file, "")?;
    writeln!(file, "        function buildPresetPositions() {{")?;
    writeln!(file, "            const rings = optimiseRingOrdering();")?;
    writeln!(file, "            const positions = {{}};")?;
    writeln!(file, "            for (const [level, nodes] of rings.entries()) {{")?;
    writeln!(file, "                const spacing = Math.max(COLUMN_GAP, NODE_SIZE + 24);")?;
    writeln!(file, "                const rowWidth = Math.max(0, (nodes.length - 1) * spacing);")?;
    writeln!(file, "                const y = level * ROW_GAP;")?;
    writeln!(file, "                nodes.forEach((id, idx) => {{")?;
    writeln!(file, "                    const x = idx * spacing - rowWidth / 2;")?;
    writeln!(file, "                    positions[id] = {{ x, y }};")?;
    writeln!(file, "                }});")?;
    writeln!(file, "            }}")?;
    writeln!(file, "            return positions;")?;
    writeln!(file, "        }}")?;
    
    writeln!(file, "        document.addEventListener('DOMContentLoaded', function() {{")?;
    writeln!(file, "            try {{")?;
    writeln!(file, "                const positions = buildPresetPositions();")?;
    writeln!(file, "                window.cy = cytoscape({{")?;
    writeln!(file, "                    container: document.getElementById('cy'),")?;
    writeln!(file, "                    elements: elements,")?;
    writeln!(file, "                    autoungrabify: true,")?;
    writeln!(file, "                    autounselectify: true,")?;
    writeln!(file, "                    wheelSensitivity: 0.15,")?;
    writeln!(file, "                    style: [")?;
    writeln!(file, "                        {{ selector: 'node', style: {{")?;
    writeln!(file, "                            'label': 'data(label)',")?;
    writeln!(file, "                            'color': '#ddd',")?;
    writeln!(file, "                            'font-size': '10px',")?;
    writeln!(file, "                            'text-valign': 'bottom',")?;
    writeln!(file, "                            'text-halign': 'center',")?;
    writeln!(file, "                            'text-margin-y': '4px',")?;
    writeln!(file, "                            'background-color': '#444',")?;
    writeln!(file, "                            'border-width': 0,")?;
    writeln!(file, "                            'border-color': 'transparent',")?;
    writeln!(file, "                            'shadow-blur': 0,")?;
    writeln!(file, "                            'shadow-opacity': 0,")?;
    writeln!(file, "                            'width': NODE_SIZE,")?;
    writeln!(file, "                            'height': NODE_SIZE,")?;
    writeln!(file, "                            'shape': 'roundrectangle'")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'node[?hasImage]', style: {{")?;
    writeln!(file, "                            'background-image': 'data(image)',")?;
    writeln!(file, "                            'background-fit': 'contain',")?;
    writeln!(file, "                            'background-opacity': 0")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'node[ingredientBucket = 1]', style: {{")?;
    writeln!(file, "                            'border-width': 2,")?;
    writeln!(file, "                            'border-color': '#4caf50',")?;
    writeln!(file, "                            'shadow-color': '#4caf50',")?;
    writeln!(file, "                            'shadow-blur': 12,")?;
    writeln!(file, "                            'shadow-opacity': 0.45")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'node[ingredientBucket = 2]', style: {{")?;
    writeln!(file, "                            'border-width': 2,")?;
    writeln!(file, "                            'border-color': '#f1c40f',")?;
    writeln!(file, "                            'shadow-color': '#f1c40f',")?;
    writeln!(file, "                            'shadow-blur': 12,")?;
    writeln!(file, "                            'shadow-opacity': 0.45")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'node[ingredientBucket = 3]', style: {{")?;
    writeln!(file, "                            'border-width': 2,")?;
    writeln!(file, "                            'border-color': '#e74c3c',")?;
    writeln!(file, "                            'shadow-color': '#e74c3c',")?;
    writeln!(file, "                            'shadow-blur': 12,")?;
    writeln!(file, "                            'shadow-opacity': 0.45")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'node[ingredientBucket = 4]', style: {{")?;
    writeln!(file, "                            'border-width': 2,")?;
    writeln!(file, "                            'border-color': '#8e44ad',")?;
    writeln!(file, "                            'shadow-color': '#8e44ad',")?;
    writeln!(file, "                            'shadow-blur': 12,")?;
    writeln!(file, "                            'shadow-opacity': 0.5")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'edge', style: {{")?;
    writeln!(file, "                            'width': 1.5,")?;
    writeln!(file, "                            'line-color': '#555',")?;
    writeln!(file, "                            'target-arrow-color': '#555',")?;
    writeln!(file, "                            'target-arrow-shape': 'triangle',")?;
    writeln!(file, "                            'source-arrow-color': '#555',")?;
    writeln!(file, "                            'source-arrow-shape': 'none',")?;
    writeln!(file, "                            'curve-style': 'bezier',")?;
    writeln!(file, "                            'opacity': 0.5")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'edge[bidirectional]', style: {{")?;
    writeln!(file, "                            'source-arrow-shape': 'triangle'")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'edge.highlighted', style: {{")?;
    writeln!(file, "                            'line-color': '#ff9f43',")?;
    writeln!(file, "                            'target-arrow-color': '#ff9f43',")?;
    writeln!(file, "                            'source-arrow-color': '#ff9f43',")?;
    writeln!(file, "                            'width': 4,")?;
    writeln!(file, "                            'opacity': 1")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'node.highlighted', style: {{")?;
    writeln!(file, "                            'border-width': 3,")?;
    writeln!(file, "                            'border-color': '#ff9f43',")?;
    writeln!(file, "                            'background-color': '#555',")?;
    writeln!(file, "                            'width': NODE_SIZE,")?;
    writeln!(file, "                            'height': NODE_SIZE")?;
    writeln!(file, "                        }} }}")?;
    writeln!(file, "                    ],")?;
    writeln!(file, "                    layout: {{")?;
    writeln!(file, "                        name: 'preset',")?;
    writeln!(file, "                        positions: function(node) {{ return positions[node.id()]; }},")?;
    writeln!(file, "                        fit: true,")?;
    writeln!(file, "                        padding: 80,")?;
    writeln!(file, "                        animate: false")?;
    writeln!(file, "                    }}")?;
    writeln!(file, "                }});")?;

    writeln!(file, "                const container = cy.container();")?;
    writeln!(file, "                container.style.touchAction = 'none';")?;
    writeln!(file, "                let panState = null;")?;
    writeln!(file, "                let suppressNextTap = false;")?;
    writeln!(file, "                let suppressTapReset = null;")?;
    writeln!(file, "                const dragThreshold = 4;")?;
    writeln!(file, "                container.addEventListener('pointerdown', function(e) {{")?;
    writeln!(file, "                    panState = {{ pointerId: e.pointerId, startX: e.clientX, startY: e.clientY, lastX: e.clientX, lastY: e.clientY, moved: false }};")?;
    writeln!(file, "                    container.setPointerCapture(e.pointerId);")?;
    writeln!(file, "                }});")?;
    writeln!(file, "                container.addEventListener('pointermove', function(e) {{")?;
    writeln!(file, "                    if (!panState || panState.pointerId !== e.pointerId) return;")?;
    writeln!(file, "                    const dx = e.clientX - panState.lastX;")?;
    writeln!(file, "                    const dy = e.clientY - panState.lastY;")?;
    writeln!(file, "                    if (!panState.moved) {{")?;
    writeln!(file, "                        const totalDx = e.clientX - panState.startX;")?;
    writeln!(file, "                        const totalDy = e.clientY - panState.startY;")?;
    writeln!(file, "                        if (Math.hypot(totalDx, totalDy) >= dragThreshold) panState.moved = true;")?;
    writeln!(file, "                    }}")?;
    writeln!(file, "                    if (dx !== 0 || dy !== 0) cy.panBy({{ x: dx, y: dy }});")?;
    writeln!(file, "                    panState.lastX = e.clientX;")?;
    writeln!(file, "                    panState.lastY = e.clientY;")?;
    writeln!(file, "                }});")?;
    writeln!(file, "                function endPan(e) {{")?;
    writeln!(file, "                    if (!panState || panState.pointerId !== e.pointerId) return;")?;
    writeln!(file, "                    if (panState.moved) {{")?;
    writeln!(file, "                        suppressNextTap = true;")?;
    writeln!(file, "                        if (suppressTapReset) clearTimeout(suppressTapReset);")?;
    writeln!(file, "                        suppressTapReset = setTimeout(function() {{ suppressNextTap = false; suppressTapReset = null; }}, 0);")?;
    writeln!(file, "                    }}")?;
    writeln!(file, "                    if (container.hasPointerCapture(e.pointerId)) container.releasePointerCapture(e.pointerId);")?;
    writeln!(file, "                    panState = null;")?;
    writeln!(file, "                }}")?;
    writeln!(file, "                container.addEventListener('pointerup', endPan);")?;
    writeln!(file, "                container.addEventListener('pointercancel', endPan);")?;

    writeln!(file, "                cy.on('tap', 'node', function(e) {{")?;
    writeln!(file, "                    if (suppressNextTap) {{ suppressNextTap = false; return; }}")?;
    writeln!(file, "                    const node = e.target;")?;
    writeln!(file, "                    cy.elements().removeClass('highlighted');")?;
    writeln!(file, "                    node.neighborhood().addClass('highlighted');")?;
    writeln!(file, "                    node.addClass('highlighted');")?;
    writeln!(file, "                }});")?;
    writeln!(file, "                cy.on('tap', function(e) {{")?;
    writeln!(file, "                    if (suppressNextTap) {{ suppressNextTap = false; return; }}")?;
    writeln!(file, "                    if (e.target === cy) cy.elements().removeClass('highlighted');")?;
    writeln!(file, "                }});")?;
    writeln!(file, "            }} catch(err) {{")?;
    writeln!(file, "                console.error('Cytoscape Init Error:', err);")?;
    writeln!(file, "                document.getElementById('cy').innerHTML = '<div style=\"padding:20px; color: red;\">Graph Layout Error: ' + err.message + '</div>';")?;
    writeln!(file, "            }}")?;
    writeln!(file, "        }});")?;
    
    writeln!(file, "        function resetGraph() {{ if(window.cy) {{ window.cy.fit(); window.cy.center(); }} }}")?;
    writeln!(file, "    </script>")?;

    writeln!(file, "    <footer><p style=\"text-align: center; color: #666; margin-top: 50px;\">Generated on {}</p></footer>", 
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"))?;
    writeln!(file, "</body>")?;
    writeln!(file, "</html>")?;

    Ok(())
}
