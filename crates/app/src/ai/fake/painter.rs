//! The fake service that paints: hills under a sky, in colors that follow
//! from what was asked for, each as fast as it is asked.

use ed_ai_client::serde_json::{Value, from_str, json};

/// What one picture costs here, in dollars.
pub const PRICE: f64 = 0.01;

/// OpenRouter's list of models that paint, shortened.
pub const MODELS: &str = r#"{"data":[
{"id":"fake/oil","name":"Fake: Oil on Canvas"},
{"id":"recraft/recraft-v4.1-flash","name":"Recraft: V4.1 Flash"},
{"id":"fake/secretive","name":"Fake: Tells no Price"}
]}"#;

/// Who offers a model and for how much.
pub fn prices(request: &str) -> String {
    let price = match request {
        r if r.contains("recraft") => PRICE,
        r if r.contains("oil") => 0.04,
        _ => return json!({"endpoints": [{"provider_name": "Fake"}]}).to_string(),
    };
    let pricing = json!([{"billable": "output_image", "unit": "image", "cost_usd": price}]);
    json!({"endpoints": [{"provider_name": "Fake", "pricing": pricing}]}).to_string()
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 4);
    for three in bytes.chunks(3) {
        let at = |i: usize| u32::from(three.get(i).copied().unwrap_or(0));
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for i in 0..4 {
            match i <= three.len() {
                true => out.push(LETTERS[(bits >> (18 - 6 * i)) as usize & 63] as char),
                false => out.push('='),
            }
        }
    }
    out
}

/// The picture for a request, as the service answers.
pub fn paint(body: &str) -> String {
    let body: Value = from_str(body).unwrap_or_default();
    let ratio = body["aspect_ratio"].as_str().unwrap_or("1:1");
    let side = |s: &str| s.parse::<f64>().unwrap_or(1.0).clamp(1.0, 21.0);
    let (w, h) = ratio.split_once(':').unwrap_or(("1", "1"));
    let ratio = side(w) / side(h);
    let (w, h) = match ratio >= 1.0 {
        true => (640, (640.0 / ratio) as usize),
        false => ((640.0 * ratio) as usize, 640),
    };
    let prompt = body["prompt"].as_str().unwrap_or_default();
    let hue = prompt
        .bytes()
        .fold(7u32, |n, b| n.wrapping_mul(31) + u32::from(b));
    let part = |shift: u32| ((hue >> shift) % 120) as f64;
    let (red, green, blue) = (part(3), part(9), part(15));
    let mut dots = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f64 / w as f64, y as f64 / h as f64);
            let hill = |at: f64, wave: f64| at + 0.12 * (fx * wave + red / 20.0).sin();
            let shade = match fy {
                fy if fy > hill(0.75, 9.0) => 0.45,
                fy if fy > hill(0.55, 5.0) => 0.75,
                _ => 1.7 - fy * 0.6,
            };
            let ink = |c: f64| ((c + 60.0) * shade).min(255.0) as u8;
            dots.extend([ink(red), ink(green), ink(blue)]);
        }
    }
    let png = crate::view::write_png(w, h, &dots, 3, 3);
    json!({"created": 1, "data": [{"b64_json": base64(&png)}], "usage": {"cost": PRICE}})
        .to_string()
}
