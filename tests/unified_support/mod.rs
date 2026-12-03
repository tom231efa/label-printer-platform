//! Shared JSON document builders for unified v3 integration tests.
use serde_json::{Value, json};

pub fn parse(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap()
}

pub fn unified_doc(color_mode: &str) -> Value {
    let mut doc = parse(
        r##"{
        "schema_version":3,"color_mode":"monochrome",
        "canvas":{"width_mm":62.0,"height_mm":24.0,"dpi":300,"type_id":"","orientation":"landscape",
          "length_mode":"fixed","margin_preset":"small",
          "margins_mm":{"top":2.0,"right":2.0,"bottom":2.0,"left":2.0},"margin_uniform":true,"bleed_mm":0.0},
        "background":{"kind":"color","color":"#FFFFFF"},"page_frame":null,
        "groups":[],"objects":[],"table_groups":[],
        "image_settings":{"algorithm":"threshold","threshold":128,"invert":false},
        "sequence":{"enabled":true,"field":"序号","mode":"segments","radix":10,"start":1,"start_text":"1",
          "step":1,"digits":3,"zero_fill":true,"thousand_sep":false,"limit":"","format":"",
          "prefix":"","suffix":"","repeat":1,"alpha_start":"A","substring_template":"",
          "substring_start":0,"substring_length":1,"substring_kind":"numeric",
          "segments":[
            {"kind":"string","text":"A-"},
            {"kind":"numeric","radix":10,"start":1,"start_text":"1","step":1,"repeat":1,
             "digits":3,"zero_fill":true,"thousand_sep":false,"limit":"","format":""}],
          "continue_offset":0,"reset_after_print":false,"reset_per_record":false},
        "guides":[{"id":"g1","axis":"x","pos_mm":10.0}],"guides_locked":false,
        "guide_regions":[],"mirror_output":false,
        "print_prefs":{"mode":"vivid","brightness":0,"color_balance":[0,0,0],"cut_mode":"full"}
    }"##,
    );
    doc["color_mode"] = json!(color_mode);
    if color_mode == "full_color" {
        doc["canvas"]["bleed_mm"] = json!(0.508);
    }
    doc
}

pub fn mono_v1_doc() -> Value {
    parse(
        r##"{"schema_version":1,"width_mm":50.0,"height_mm":18.0,"dpi":360,"type_id":"general","objects":[]}"##,
    )
}

pub fn color_v2_doc() -> Value {
    parse(
        r##"{
        "schema_version":2,"color_mode":"full_color",
        "canvas":{"width_mm":50.0,"length_mm":85.0,"auto_length":false,"orientation":"horizontal",
          "margin_preset":"small","margin_mm":{"top":2.0,"right":2.0,"bottom":2.0,"left":2.0},
          "bleed_mm":0.0,"reference_dpi":320},
        "background":{"kind":"color","color":"#FFFFFF"},"frame":null,"objects":[],
        "print_prefs":{"mode":"vivid","brightness":0,"color_balance":[0,0,0],"cut_mode":"full"}
    }"##,
    )
}

fn v3_obj(id: &str, kind: &str, parent_id: Option<&str>, extra_json: &str) -> Value {
    let mut base = parse(
        r##"{"id":"","type":"","name":"","parent_id":null,"x_mm":4.0,"y_mm":4.0,
        "width_mm":20.0,"height_mm":10.0,"rotation_deg":0.0,"flip_x":false,"flip_y":false,
        "opacity":1.0,"visible":true,"locked":false}"##,
    );
    base["id"] = json!(id);
    base["type"] = json!(kind);
    base["name"] = json!(kind);
    base["parent_id"] = json!(parent_id);
    if let (Some(dst), Some(src)) = (base.as_object_mut(), parse(extra_json).as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    base
}

fn v3_colored(id: &str, kind: &str, parent: Option<&str>, color: &str, extra: &str) -> Value {
    let mut o = v3_obj(id, kind, parent, extra);
    o["color"] = json!(color);
    o
}

pub fn v3_text(id: &str, parent_id: Option<&str>, color: &str) -> Value {
    v3_colored(
        id,
        "text",
        parent_id,
        color,
        r##"{"content":"编号 {{序号}}","font_family":"sans-serif","font_size_mm":4.0,
        "bold":false,"italic":false,"underline":false,"double_underline":false,"strike":false,
        "double_strike":false,"vertical":false,"wrap_text":true,"fix_frame_size":true,
        "keep_aspect":true,"thousand_sep":false,"invert_text":false,"align":"left",
        "valign":"middle","baseline":"standard","line_height":1.2,"letter_spacing_mm":0.0,
        "text_scale_x":1.0,"text_scale_y":1.0,"text_path":"straight","arc_degrees":120.0,
        "arc_radius_mm":12.0,"text_box_mode":"fixed_frame_wrap","mono_effect":"none",
        "outline_width_mm":0.3,"background_fill":"transparent","background_color":"#FFFFFF",
        "color_deco":{"style":"none","stroke_color":"#FFFFFF","stroke_width_mm":0.4,
          "shadow_color":"#000000","shadow_opacity":0.35,"shadow_blur_mm":0.8,
          "shadow_offset_x_mm":0.4,"shadow_offset_y_mm":0.4}}"##,
    )
}

pub fn v3_datetime(id: &str, color: &str) -> Value {
    let mut o = v3_text(id, None, color);
    let m = o.as_object_mut().unwrap();
    m.remove("content");
    m.insert("type".into(), json!("datetime"));
    m.insert("name".into(), json!("datetime"));
    for (k, v) in parse(
        r##"{"dt_format":"YYYY-MM-DD","dt_update_mode":"at_print","dt_fixed_value":"2026-12-01T08:00:00",
        "dt_half_width":true,"dt_offset":{"years":0,"months":1,"weeks":0,"days":0,"hours":0,"minutes":0},
        "dt_offset_field":"","dt_offset_field_unit":"days","dt_offset_field_sign":1}"##,
    )
    .as_object()
    .unwrap()
    {
        m.insert(k.clone(), v.clone());
    }
    o
}

pub fn v3_img_table(id: &str, asset_id: &str) -> Value {
    let mut tbl = parse(
        r##"{"id":"","rows":1,"columns":1,"x_mm":2.0,"y_mm":2.0,"width_mm":20.0,"height_mm":10.0,
        "font_size_mm":3.0,"line_width_mm":0.25,"line_style":"solid","padding_mm":0.5,"cells":[
        {"row":0,"col":0,"rowspan":1,"colspan":1,"text":"","kind":"image",
         "image":{"asset_id":"","fit":"contain","flip_x":false,"flip_y":false,
         "transparent_bg":false,"crop_rect":{"x":0.0,"y":0.0,"w":1.0,"h":1.0}}}]}"##,
    );
    tbl["id"] = json!(id);
    tbl["cells"][0]["image"]["asset_id"] = json!(asset_id);
    json!([tbl])
}

pub fn v3_barcode(id: &str, color: &str) -> Value {
    v3_colored(
        id,
        "barcode",
        None,
        color,
        r##"{"content":"12345678","symbology":"QR_CODE","size_mode":"mm","scale":3,"bar_height":60,
        "narrow_bar_mm":0.35,"include_text":false,
        "options":{"qr_ec_level":"H","qr_version":4},"partial_sequence":null}"##,
    )
}

pub fn v3_image(id: &str, asset_id: Option<&str>, inline_source: Option<&str>) -> Value {
    let mut o = v3_obj(
        id,
        "image",
        None,
        r##"{"asset_id":null,"inline_source":null,"natural_width":8,"natural_height":8,"fit":"contain",
        "crop_rect":{"x":0.0,"y":0.0,"w":1.0,"h":1.0},"trim_shape":"rectangle","transparent_bg":false,
        "filter":{"preset":"none","brightness":0,"contrast":0,"saturation":0},"bicolor_mode":"dither"}"##,
    );
    o["asset_id"] = json!(asset_id);
    o["inline_source"] = json!(inline_source);
    o
}

pub fn v3_image_asset(id: &str, asset_id: &str) -> Value {
    v3_image(id, Some(asset_id), None)
}

pub fn v3_shape(id: &str, shape_kind: &str, fill: &str, stroke: &str) -> Value {
    let mut o = v3_obj(
        id,
        "shape",
        None,
        r##"{"shape_kind":"rect","radius_mm":1.0,"sides":6,"star":false,"star_ratio":50.0,
        "arc_kind":"pie","start_angle":0.0,"end_angle":270.0,"fill_pattern":"solid",
        "stroke_width_mm":0.3,"line_style":"solid","dash":[]}"##,
    );
    o["shape_kind"] = json!(shape_kind);
    o["fill_color"] = json!(fill);
    o["stroke_color"] = json!(stroke);
    o
}

pub fn v3_line(id: &str, stroke: &str) -> Value {
    let mut o = v3_obj(
        id,
        "line",
        None,
        r##"{"height_mm":2.0,"stroke_width_mm":0.4,"line_style":"dash","dash":[2.0,1.0],
        "start_cap":"circle","end_cap":"arrow_filled","cap_angle":30.0,"cap_length_mm":2.0}"##,
    );
    o["stroke_color"] = json!(stroke);
    o
}

pub fn v3_symbol(id: &str, color: &str) -> Value {
    v3_colored(
        id,
        "symbol",
        None,
        color,
        r##"{"symbol_id":"arrow-right"}"##,
    )
}

pub fn v3_sticker(id: &str, overrides: Value) -> Value {
    let mut o = v3_obj(id, "sticker", None, r##"{"sticker_id":"office-star"}"##);
    o["palette_overrides"] = overrides;
    o
}

pub fn v3_frame(id: &str, color: &str) -> Value {
    v3_colored(
        id,
        "frame",
        None,
        color,
        r##"{"frame_id":"rounded","stroke_mm":0.4,"corner_mm":2.0}"##,
    )
}

pub fn v3_group(id: &str, name: &str, parent_id: Option<&str>) -> Value {
    json!({"id": id, "name": name, "parent_id": parent_id, "collapsed": false, "visible": true, "locked": false})
}

pub fn bg_image(asset_id: &str) -> Value {
    let mut bg = parse(
        r##"{"kind":"image","asset_id":"","fit":"cover","crop_rect":{"x":0,"y":0,"w":1,"h":1},
        "filter":{"preset":"none","brightness":0,"contrast":0,"saturation":0},"opacity":0.9}"##,
    );
    bg["asset_id"] = json!(asset_id);
    bg
}
