/**
 * Chinese UI labels for Wave 3 library/data/layout/sequence fixes (L1).
 * Every value obeys site-wide wording rules (<= 20 rendered chars, no forbidden
 * terms, no exclamation marks, no trailing Chinese period).
 */
export const UNIFIED_FIX_L1_LABELS_ZH_CN: Readonly<Record<string, string>> = {
  // UF-19: Official label file format display labels
  "uLib.import.fmt.brother_lbx": "Brother LBX 标签",
  "uLib.import.fmt.brother_lbl": "Brother LBL 标签",
  "uLib.import.fmt.epson_leb": "Epson LEB 标签",
  "uLib.import.fmt.epson_lea": "Epson LEA 标签",
  "uLib.import.fmt.epson_layout_xml": "Epson XML 标签",
  "uLib.import.fmt.epson_dt3": "Epson DT3 文件",
  "uLib.import.fmt.zip": "ZIP 压缩包",
  "uLib.import.fmt.pdf": "PDF 文档",
  "uLib.import.fmt.image": "{ext} 图片",
  "uLib.import.fmt.unknown": "未知格式",

  // Template library supply filter (special-shape supply-gated templates)
  "uLib.tpl.filterMedia": "耗材",
  "uLib.tpl.filterMediaTip": "按耗材筛选专用模板",
  "uLib.tpl.media.current": "当前耗材",
  "uLib.tpl.media.tape": "标准标签带",
  "uLib.tpl.media.die_cut": "模切标签",
  "uLib.tpl.media.die_cut_round": "圆形模切",
  "uLib.tpl.media.cd_dvd": "光盘圆标",
  "uLib.tpl.media.die_cut_oval": "椭圆模切",
  "uLib.tpl.media.flag": "模切旗帜",
  "uLib.tpl.media.tube": "套管",
  "uLib.tpl.media.self_laminating": "自覆膜",
  "uLib.tpl.media.fabric": "布带",
  "uLib.tpl.media.ribbon": "缎带",
  "uLib.tpl.media.wristband": "腕带",
  "uLib.tpl.media.price_tag": "折叠价签",
  "uLib.tpl.media.glasses": "眼镜标签",
  "uLib.tpl.media.self_expiring": "自失效标签",
  "uLib.tpl.media.folder": "文件夹带",

  // V-28: Data merge metadata row/column counts
  "dataMerge.ds.counts": "{visible} / {total} 行 · {cols} 列",
  "dataMerge.ds.countsJoint": "{visible}/{total} 行 · {cols}+{joint} 列",

  // P-19: Background photo crop controls
  "uLib.bg.crop": "裁剪背景",
  "uLib.bg.cropX": "水平偏移",
  "uLib.bg.cropY": "垂直偏移",
  "uLib.bg.cropZoom": "裁剪缩放",

  // P-14: Unitized table / layout wizard labels
  "uTableWiz.bc.sizeIn": "按英寸",
  "uLayout.sizePreviewUnit": "{width} × {height} {unit}",
};
