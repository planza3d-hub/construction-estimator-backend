//! The words that are looked for in what design magazines write. The web app
//! tags its designs with the same ids (`frontend/src/lib/trends`).

pub struct Topic {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: &'static str,
    /// Lower case; matched as whole words.
    words: &'static [&'static str],
}

const fn t(kind: &'static str, id: &'static str, name: &'static str, words: &'static [&'static str]) -> Topic {
    Topic { id, name, kind, words }
}

pub const TOPICS: &[Topic] = &[
    t("colour", "sage", "Sage green", &["sage", "soulful sage", "grey-green", "gray-green"]),
    t("colour", "olive", "Olive", &["olive green", "olive"]),
    t("colour", "emerald", "Deep green", &["emerald", "forest green", "bottle green", "dark green", "deep green"]),
    t("colour", "aqua", "Aqua and turquoise", &["aqua", "turquoise", "aqua splash", "teal"]),
    t("colour", "blue", "Navy and cobalt", &["navy", "cobalt", "deep blue", "dark blue", "indigo"]),
    t("colour", "burgundy", "Burgundy", &["burgundy", "oxblood", "wine red", "aubergine", "plum", "maroon"]),
    t("colour", "terracotta", "Terracotta", &["terracotta", "terracottas", "rust", "ochre", "burnt orange", "clay"]),
    t("colour", "chocolate", "Chocolate brown", &["chocolate", "dark brown", "chocolate brown", "mocha", "espresso", "brown"]),
    t("colour", "butter", "Butter yellow", &["butter yellow", "buttery", "pale yellow", "soft yellow", "yellow"]),
    t("colour", "blush", "Blush and pink", &["blush", "pink", "dusty rose", "peony", "peach"]),
    t("colour", "cream", "Cream and warm white", &["cream", "off-white", "warm white", "ivory", "beige", "warm neutrals", "neutrals"]),
    t("colour", "black", "Black and charcoal", &["charcoal", "matte black", "all-black", "black"]),
    t("material", "walnut", "Walnut", &["walnut"]),
    t("material", "oak", "Oak", &["oak", "white oak", "pale wood", "light wood"]),
    t("material", "teak", "Teak", &["teak", "rosewood", "sheesham"]),
    t("material", "marble", "Marble", &["marble", "calacatta", "carrara", "statuario"]),
    t("material", "travertine", "Travertine", &["travertine"]),
    t("material", "stone", "Natural stone", &["natural stone", "limestone", "sandstone", "granite", "quartzite", "soapstone", "slate", "stonework"]),
    t("material", "brass", "Brass and bronze", &["brass", "bronze", "aged metal", "aged metals", "copper"]),
    t("material", "brick", "Brick", &["brick", "bricks", "brickwork"]),
    t("material", "concrete", "Concrete", &["concrete", "microcement"]),
    t("material", "limewash", "Limewash and plaster", &["limewash", "plaster", "tadelakt", "lime plaster"]),
    t("material", "tile", "Glazed tile", &["zellige", "ceramic tiles", "tiles", "tiled", "tile"]),
    t("material", "terrazzo", "Terrazzo", &["terrazzo"]),
    t("material", "cane", "Cane and rattan", &["cane", "rattan", "wicker", "bamboo"]),
    t("material", "boucle", "Bouclé and wool", &["boucle", "bouclé", "wool", "sheepskin"]),
    t("material", "velvet", "Velvet", &["velvet", "mohair"]),
    t("style", "japandi", "Japandi", &["japandi", "wabi-sabi", "wabi sabi", "zen"]),
    t("style", "minimal", "Minimal", &["minimalist", "minimalism", "minimal", "pared-back"]),
    t("style", "maximal", "Colour and pattern", &["maximalist", "maximalism", "patterned", "pattern", "colour drenching", "color drenching", "drenched"]),
    t("style", "midcentury", "Mid-century", &["mid-century", "midcentury", "modernist"]),
    t("style", "classic", "New classic", &["art deco", "neoclassical", "heritage", "traditional", "victorian", "georgian", "panelling", "paneling"]),
    t("style", "tropical", "Tropical modern", &["tropical", "courtyard", "courtyards", "verandah", "verandahs"]),
    t("style", "industrial", "Industrial", &["industrial", "warehouse", "loft"]),
    t("style", "brutalist", "Brutalist", &["brutalist", "brutalism", "fair-faced"]),
    t("element", "curves", "Curves and arches", &["curved", "curves", "arched", "arches", "arch", "rounded"]),
    t("element", "fluted", "Fluted and slatted", &["fluted", "reeded", "slatted", "slats", "ribbed"]),
    t("element", "island", "Kitchen islands", &["kitchen island", "kitchen islands", "islands"]),
    t("element", "glow", "Layered light", &["ambient lighting", "layered lighting", "mood lighting", "sconces", "wall lights", "pendant lights", "lighting"]),
    t("element", "panel", "Wall panelling", &["wood panelling", "wood paneling", "panelled", "paneled", "wall panels", "wood-panelled"]),
    t("element", "plants", "Indoor greenery", &["houseplants", "indoor garden", "indoor gardens", "biophilic", "greenery", "planting"]),
    t("room", "kitchen", "Kitchen", &["kitchen", "kitchens", "pantry"]),
    t("room", "tv", "Living room", &["living room", "living rooms", "lounge", "media wall", "fireplace", "sofa"]),
    t("room", "wardrobe", "Bedroom and wardrobe", &["bedroom", "bedrooms", "wardrobe", "wardrobes", "closet", "dressing room"]),
    t("room", "bath", "Bathroom", &["bathroom", "bathrooms", "powder room", "shower", "bathtub"]),
    t("room", "pooja", "Pooja and quiet rooms", &["pooja", "puja", "mandir", "prayer room", "meditation room", "shrine"]),
    t("room", "front", "House fronts", &["facade", "façade", "facades", "façades", "exterior", "exteriors", "cladding", "elevation"]),
    t("room", "floor", "Floors", &["flooring", "floors", "wooden floor", "wood floor", "floor tiles", "parquet", "herringbone", "driveway", "paving"]),
    t("room", "ceiling", "Ceilings", &["ceiling", "ceilings", "coffered", "beams"]),
    t("room", "paint", "Paint", &["paint", "paints", "painted", "paint colour", "paint colours", "paint color", "paint colors", "wall colour", "wall color"]),
    t("country", "IT", "Italy", &["italy", "italian", "milan", "rome", "tuscany", "venice"]),
    t("country", "JP", "Japan", &["japan", "japanese", "tokyo", "kyoto", "osaka"]),
    t("country", "IN", "India", &["india", "indian", "mumbai", "bangalore", "bengaluru", "delhi", "gujarat", "kerala", "hyderabad", "chennai", "pune", "ahmedabad"]),
    t("country", "DK", "Denmark", &["denmark", "danish", "copenhagen", "scandinavian", "nordic"]),
    t("country", "GB", "United Kingdom", &["uk", "britain", "british", "london", "england", "scotland"]),
    t("country", "FR", "France", &["france", "french", "paris", "parisian"]),
    t("country", "US", "United States", &["usa", "american", "california", "new york", "los angeles", "texas", "brooklyn"]),
    t("country", "AE", "United Arab Emirates", &["uae", "dubai", "abu dhabi", "emirates"]),
    t("country", "MA", "Morocco", &["morocco", "moroccan", "marrakech", "marrakesh"]),
    t("country", "MX", "Mexico", &["mexico", "mexican", "oaxaca"]),
    t("country", "BR", "Brazil", &["brazil", "brazilian", "sao paulo", "são paulo", "rio de janeiro"]),
    t("country", "AU", "Australia", &["australia", "australian", "melbourne", "sydney"]),
];

/// Lower case, every run of other characters one space, a space at both ends.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

/// Topics a text writes about.
pub fn found(text: &str) -> Vec<String> {
    let text = plain(text);
    TOPICS.iter().filter(|t| t.words.iter().any(|w| text.contains(&plain(w)))).map(|t| t.id.to_string()).collect()
}

/// Readable text of a piece of HTML.
pub fn text_of(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => {
                tag = false;
                out.push(' ');
            }
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&nbsp;", " ").replace("&#8217;", "’").replace("&#8216;", "‘").replace("&#8211;", "–").replace("&#038;", "&").replace("&#124;", "|").replace("&quot;", "\"").replace("&#39;", "'").split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn finds_whole_words_only() {
        assert_eq!(found("A walnut-clad kitchen in São Paulo"), ["walnut", "kitchen", "BR"]);
        // "message" is not sage, "soaked" is not oak, "Ukraine" is not the UK
        assert!(found("The message soaked Ukraine").is_empty());
        assert_eq!(found("Mid-Century calm"), ["midcentury"]);
    }

    #[test]
    fn reads_html_without_its_addresses() {
        assert_eq!(text_of("<p class=\"oak\">Lime&nbsp;<b>plaster</b> &#038; stone</p>"), "Lime plaster & stone");
    }

    #[test]
    fn ids_are_used_once() {
        let ids: HashSet<_> = TOPICS.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), TOPICS.len());
    }
}
