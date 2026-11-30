#!/usr/bin/env python3
"""Render 2x HiDPI UI review sheets (2.1 themes, 2.2/3.1 icons, 2.3 fold/heading options)."""

import argparse
from html import escape
from pathlib import Path
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import ui_review as ur


def lum(hex_c):
    r, g, b = int(hex_c[1:3], 16) / 255, int(hex_c[3:5], 16) / 255, int(hex_c[5:7], 16) / 255
    def f(v): return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4
    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)


def contrast_ratio(a, b):
    la, lb = lum(a), lum(b)
    return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)


def mix(a, b, t):
    ra, ga, ba = int(a[1:3], 16), int(a[3:5], 16), int(a[5:7], 16)
    rb, gb, bb = int(b[1:3], 16), int(b[3:5], 16), int(b[5:7], 16)
    return "#{:02x}{:02x}{:02x}".format(
        round(ra * (1 - t) + rb * t),
        round(ga * (1 - t) + gb * t),
        round(ba * (1 - t) + bb * t),
    )


def save_svg_png(out_dir, name, width, height, font_stack, body, scale=2.0):
    svg = (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" '
        f'width="{width}" height="{height}" xml:space="preserve">\n'
        f'<g font-family="{font_stack}" font-size="14" style="font-variant-ligatures:none">\n'
        f'{body}\n</g></svg>\n'
    )
    sp = out_dir / f"{name}.svg"
    pp = out_dir / f"{name}.png"
    sp.write_text(svg, encoding="utf-8")
    if ur._PNG.available:
        ok = ur._PNG.render(sp, pp, width, height, scale=scale)
        print(f"Wrote {pp if ok else sp}")
    else:
        print(f"Wrote {sp} (install librsvg for PNG output)")


def render_themes_sheet(out_dir, font_stack, scale):
    w, h = 1260, 1020
    parts = [
        f'<rect width="{w}" height="{h}" fill="#11111b"/>',
        '<text x="20" y="28" fill="#cdd6f4" font-weight="700" font-size="16">'
        '2.1 全 6 套 RGB 主题配色体系对比：现行 (Accents 混用) vs 提案 (Heading 梯度与 Semantic 语义槽分离)</text>',
    ]
    themes_data = [
        (
            "gruvbox-light (基准参考 · G2)", "#fbf1c7", "#3c3836", "#665c54", "#f2e5bc", True,
            ["#9d0006", "#076678", "#386c4d", "#8f3f71", "#9c4f0b", "#5a6310"],
            ["#9d0006", "#076678", "#386c4d", "#8f3f71", "#9c4f0b", "#5a6310"],
            ["#9d0006", "#076678", "#386c4d", "#8f3f71", "#9c4300", "#5c534a", "#af3a03"],
            "G2 精调：Warn 提深偏橙(#9c4300 5.2:1) + Quote 暖炭灰(#5c534a 6.0:1) 彻底拉开区分度",
        ),
        (
            "gruvbox-dark", "#282828", "#ebdbb2", "#a89984", "#32302f", False,
            ["#fabd2f", "#83a598", "#8ec07c", "#d3869b", "#fe8019", "#b8bb26"],
            ["#fabd2f", "#83a598", "#b8bb26", "#d3869b", "#fe8019", "#8ec07c"],
            ["#fc6553", "#83a598", "#b8bb26", "#d3869b", "#fabd2f", "#8ec07c", "#fe8019"],
            "现行 Danger=黄(#fabd2f)！提案：Danger=红#fc6553(WCAG>=4.5)，Tip=绿#b8bb26，Warn=黄#fabd2f，Quote=青#8ec07c",
        ),
        (
            "catppuccin-mocha", "#1e1e2e", "#cdd6f4", "#a6adc8", "#262638", False,
            ["#cba6f7", "#89b4fa", "#a6e3a1", "#f5c2e7", "#fab387", "#94e2d5"],
            ["#cba6f7", "#89b4fa", "#a6e3a1", "#f5c2e7", "#fab387", "#94e2d5"],
            ["#f38ba8", "#89b4fa", "#a6e3a1", "#cba6f7", "#f9e2af", "#94e2d5", "#fab387"],
            "现行 Danger=紫(#cba6f7)！提案：H1 保留紫，Danger=红#f38ba8，Important=紫#cba6f7，Warn=黄#f9e2af，Code=桃#fab387",
        ),
        (
            "catppuccin-latte", "#eff1f5", "#272938", "#55576c", "#e6e9ef", True,
            ["#6c36a7", "#175591", "#255b3a", "#96285b", "#85450e", "#2e575f"],
            ["#6c36a7", "#175591", "#255b3a", "#96285b", "#85450e", "#2e575f"],
            ["#b51738", "#175591", "#255b3a", "#6c36a7", "#9a5204", "#2e575f", "#a14312"],
            "现行 Danger=紫(#6c36a7)！提案：H1 保留紫，Danger=深红#b51738，Important=紫#6c36a7，Warn=琥珀#9a5204",
        ),
        (
            "paper", "#fcfcf9", "#22232a", "#565661", "#f1f2f4", True,
            ["#253d79", "#185a81", "#265c53", "#793b70", "#84320c", "#43561b"],
            ["#253d79", "#185a81", "#265c53", "#793b70", "#84320c", "#43561b"],
            ["#b42318", "#185a81", "#265c53", "#793b70", "#9a4a06", "#4b5563", "#84320c"],
            "现行 Danger=藏青(#253d79)与 Info 撞色！提案：H1 保留藏青，Danger=印染红#b42318，Quote=石板灰#4b5563",
        ),
        (
            "sepia", "#f4e6cd", "#33251e", "#635044", "#e9dac0", True,
            ["#762f2d", "#254f62", "#375840", "#753955", "#793a0e", "#4d561b"],
            ["#762f2d", "#254f62", "#375840", "#753955", "#793a0e", "#4d561b"],
            ["#9e2320", "#254f62", "#2f5d40", "#753955", "#8a4b08", "#5b5548", "#793a0e"],
            "现行 Danger 偏暗褐且 Quote 偏绿；提案：Danger=朱砂红#9e2320，Quote=暖羊皮灰#5b5548，语义更明晰",
        ),
    ]
    ty = 44
    slot_names = [("󰳦 Danger", 0), ("󰎚 Note", 1), ("󰌶 Tip", 2), ("󰓎 Imp", 3), ("󰀪 Warn", 4), ("󱆨 Quote", 5)]
    for name, bg, fg, muted, code_bg, is_light, cur, ph, ps, note in themes_data:
        th = 152
        parts.append(f'<rect x="16" y="{ty}" width="{w - 32}" height="{th}" rx="6" fill="{bg}" stroke="#45475a"/>')
        parts.append(f'<text x="28" y="{ty + 22}" fill="{fg}" font-weight="700">{escape(name)}</text>')
        parts.append(f'<text x="275" y="{ty + 22}" fill="{muted}" font-size="12">{escape(note)}</text>')
        parts.append(f'<text x="28" y="{ty + 50}" fill="{muted}" font-size="12" font-weight="700">现行 Callout:</text>')
        sx = 142
        for sname, sidx in slot_names:
            c = cur[sidx]
            sbg = mix(bg, c, 0.08 if not is_light else 0.07)
            ratio = contrast_ratio(c, sbg)
            parts.append(f'<rect x="{sx}" y="{ty + 34}" width="172" height="24" rx="2" fill="{sbg}"/>')
            parts.append(f'<rect x="{sx}" y="{ty + 34}" width="3" height="24" fill="{c}"/>')
            parts.append(f'<text x="{sx + 9}" y="{ty + 51}" fill="{c}" font-weight="700" font-size="13">{escape(sname)}</text>')
            parts.append(f'<text x="{sx + 108}" y="{ty + 51}" fill="{muted}" font-size="11">{ratio:.1f}:1</text>')
            sx += 180
        parts.append(f'<text x="28" y="{ty + 86}" fill="{fg}" font-size="12" font-weight="700">提案 Semantic:</text>')
        sx = 142
        for idx, (sname, _) in enumerate(slot_names):
            c = ps[idx]
            sbg = mix(bg, c, 0.08 if not is_light else 0.07)
            ratio = contrast_ratio(c, sbg)
            parts.append(f'<rect x="{sx}" y="{ty + 70}" width="172" height="24" rx="2" fill="{sbg}"/>')
            parts.append(f'<rect x="{sx}" y="{ty + 70}" width="3" height="24" fill="{c}"/>')
            parts.append(f'<text x="{sx + 9}" y="{ty + 87}" fill="{c}" font-weight="700" font-size="13">{escape(sname)}</text>')
            parts.append(f'<text x="{sx + 108}" y="{ty + 87}" fill="{muted}" font-size="11">{ratio:.1f}:1</text>')
            sx += 180
        parts.append(f'<text x="28" y="{ty + 124}" fill="{muted}" font-size="12" font-weight="700">提案 H1–H6:</text>')
        hx = 142
        for i, hc in enumerate(ph):
            parts.append(f'<text x="{hx}" y="{ty + 124}" fill="{hc}" font-weight="700" font-size="13">H{i + 1} 标题</text>')
            hx += 86
        ic_c = ps[6]
        parts.append(f'<rect x="{hx + 10}" y="{ty + 108}" width="128" height="22" rx="2" fill="{code_bg}"/>')
        parts.append(f'<text x="{hx + 18}" y="{ty + 124}" fill="{ic_c}" font-size="13">inline_code()</text>')
        ins_bg = mix(bg, ps[2], 0.14 if is_light else 0.16)
        del_bg = mix(bg, ps[0], 0.13 if is_light else 0.17)
        parts.append(f'<rect x="{hx + 148}" y="{ty + 108}" width="92" height="22" rx="2" fill="{ins_bg}"/>')
        parts.append(f'<text x="{hx + 156}" y="{ty + 124}" fill="{ps[2]}" font-size="13">+ diff add</text>')
        parts.append(f'<rect x="{hx + 248}" y="{ty + 108}" width="92" height="22" rx="2" fill="{del_bg}"/>')
        parts.append(f'<text x="{hx + 256}" y="{ty + 124}" fill="{ps[0]}" font-size="13">- diff del</text>')
        ty += th + 10
    save_svg_png(out_dir, "sheet-a-themes-audit", w, h, font_stack, "\n".join(parts), scale)


def render_fold_sheet(out_dir, font_stack, scale):
    w, h = 1220, 968
    rows = [f'<rect width="{w}" height="{h}" fill="#181825"/>']

    def panel(x, y, pw, ph, bg, fg, muted, accent, folded_bg, title, is_light=False):
        parts = [
            f'<rect x="{x}" y="{y}" width="{pw}" height="{ph}" rx="6" fill="{bg}" stroke="{muted}" stroke-opacity="0.3"/>',
            f'<text x="{x + 16}" y="{y + 26}" fill="{accent}" font-weight="700">{escape(title)}</text>',
        ]
        opts = [
            ("Current (现行)", "▶", "▾", "▸", "▪", "▸", "大小悬殊：▶ 比 ▾ 大4倍；▸ 极小"),
            ("A. Octicons 尖括号", "", "", "", "▪", "", "Neovim/Obsidian 风格，利落对称"),
            ("B. Codicons 纤细尖括号", "", "", "", "▪", "", "VS Code 纤细线宽，极轻不抢正文"),
            ("C. Material 尖括号", "󰅂", "󰅀", "󰅂", "▪", "󰅂", "与 Callout 100% 同家族 Material"),
            ("D. Material 对称小三角", "󰍟", "󰍝", "󰍟", "▪", "󰍟", "实心三角但尺寸完全配对、居中"),
            ("E. FA 纤细折角", "", "", "", "▪", "", "极细单线角，低存在感刊物风"),
            ("F. FA 实心小三角", "", "", "", "▪", "", "紧凑清晰，实心三角最佳平衡"),
            ("G. 轻框折角 + 竖轨", "󰧛", "󰧗", "▎", "▪", "▫", "轻框折角 + 选行 ▎ 导轨 + H4 ▫"),
        ]
        cy = y + 48
        for label, col_i, exp_i, sel_i, h3_i, h4_i, note in opts:
            parts.append(f'<text x="{x + 16}" y="{cy + 15}" fill="{muted}" font-weight="700">{escape(label)}</text>')
            bx = x + 225
            parts.append(f'<rect x="{bx}" y="{cy}" width="210" height="22" rx="2" fill="{folded_bg}"/>')
            parts.append(f'<text x="{bx + 8}" y="{cy + 16}" fill="{accent}" font-weight="700">{escape(col_i)}</text>')
            parts.append(f'<text x="{bx + 26}" y="{cy + 16}" fill="{fg}">折叠块  ··· +8 lines</text>')
            ex = bx + 224
            parts.append(f'<text x="{ex}" y="{cy + 16}" fill="{muted}">{escape(exp_i)}</text>')
            parts.append(f'<text x="{ex + 18}" y="{cy + 16}" fill="{fg}" font-weight="700">展开 Details</text>')
            hx = ex + 150
            parts.append(f'<text x="{hx}" y="{cy + 16}" fill="{"#265c53" if is_light else "#a6e3a1"}" font-weight="700">{escape(h3_i)} H3</text>')
            parts.append(f'<text x="{hx + 60}" y="{cy + 16}" fill="{"#793b70" if is_light else "#f5c2e7"}" font-weight="700">{escape(h4_i)} H4</text>')
            px = hx + 132
            parts.append(f'<rect x="{px}" y="{cy}" width="128" height="22" rx="2" fill="{folded_bg}"/>')
            parts.append(f'<text x="{px + 6}" y="{cy + 16}" fill="{accent}" font-weight="700">{escape(sel_i)} 选中项</text>')
            parts.append(f'<text x="{px + 142}" y="{cy + 16}" fill="{muted}" font-size="13">{escape(note)}</text>')
            cy += 42
        if not is_light:
            cy += 8
            parts.append(f'<line x1="{x + 16}" y1="{cy}" x2="{x + pw - 16}" y2="{cy}" stroke="{muted}" stroke-opacity="0.3"/>')
            cy += 24
            parts.append(f'<text x="{x + 16}" y="{cy}" fill="{accent}" font-weight="700">H1–H6 标题前缀梯度对比（保持 H1 ▌ / H2 ▎ 不变，仅对比 H3–H6）:</text>')
            h_opts = [
                ("现行方案", ("▌ H1", "▎ H2", "▪ H3", "▸ H4", "· H5", "· H6")),
                ("几何配对（实方→空方→点）", ("▌ H1", "▎ H2", "▪ H3", "▫ H4", "· H5", "· H6")),
                ("方+Codicon（实方→→点）", ("▌ H1", "▎ H2", "▪ H3", " H4", "· H5", "· H6")),
                ("方+Octicon（实方→→点）", ("▌ H1", "▎ H2", "▪ H3", " H4", "· H5", "· H6")),
                ("菱+空菱（◆→◇→·）", ("▌ H1", "▎ H2", "◆ H3", "◇ H4", "· H5", "· H6")),
            ]
            cols = ["#cba6f7", "#89b4fa", "#a6e3a1", "#f5c2e7", "#fab387", "#a6adc8"]
            cy += 26
            for name, items in h_opts:
                parts.append(f'<text x="{x + 16}" y="{cy}" fill="{muted}">{escape(name)}</text>')
                ix = x + 245
                for idx, item in enumerate(items):
                    extra = ' font-style="italic"' if idx == 5 else ' font-weight="700"'
                    parts.append(f'<text x="{ix}" y="{cy}" fill="{cols[idx]}"{extra}>{escape(item)}</text>')
                    ix += 110
                cy += 25
        return "\n".join(parts)

    rows.append(panel(16, 16, w - 32, 558, "#1e1e2e", "#cdd6f4", "#a6adc8", "#89b4fa", "#2b3248",
                      "2.3 折叠符 / 选中符 / H4 候选方案（Catppuccin Mocha · Mono Nerd Font + 霞鹜新致宋）", False))
    rows.append(panel(16, 588, w - 32, 366, "#fcfcf9", "#22232a", "#565661", "#185a81", "#e5eef4",
                      "浅色主题对照（Paper · Mono Nerd Font + 霞鹜新致宋）", True))
    save_svg_png(out_dir, "sheet-b-fold-candidates", w, h, font_stack, "\n".join(rows), scale)


def render_icons_sheet(out_dir, font_stack, scale):
    w, h = 1240, 890
    parts = [
        f'<rect width="{w}" height="{h}" fill="#1e1e2e"/>',
        '<text x="20" y="30" fill="#cba6f7" font-weight="700" font-size="16">'
        '2.2 &amp; 3.1 全量图标 Nerd Font 优先方案对照（全部经 TTF post 表校验 · Mono NF + 霞鹜新致宋）</text>',
    ]

    def section_hdr(y, text):
        return (
            f'<rect x="20" y="{y}" width="{w - 40}" height="24" rx="3" fill="#262638"/>'
            f'<text x="30" y="{y + 17}" fill="#89b4fa" font-weight="700">{escape(text)}</text>'
        )

    y = 48
    parts.append(section_hdr(y, "1. 任务列表 7 态（现行 ☐☑◒ 落入 2 格中文字体碰撞文字 → 全量切 Material 同源 1 格图标）"))
    y += 38
    tasks = [
        ("[ ] 待办", "☐", "󰄱", "󰄱", "#a6adc8", "checkbox_blank_outline"),
        ("[x] 完成", "☑", "󰄲", "󰱒", "#a6e3a1", "checkbox_marked / marked_outline"),
        ("[-] 取消", "⊟", "󰅖", "󰅘", "#a6adc8", "close / close_box_outline"),
        ("[/] 进行", "◒", "󰔟", "󰪡", "#fab387", "timer_sand / circle_slice_4"),
        ("[?] 疑问", "⍰", "󰘥", "󰘥", "#f9e2af", "help_circle_outline"),
        ("[!] 重要", "◈", "󰀪", "󰓎", "#f38ba8", "alert_outline / star"),
        ("[>] 延期", "▸", "󰁔", "", "#89b4fa", "md-arrow_right / cod-arrow_right"),
    ]
    parts.append(f'<text x="30" y="{y}" fill="#a6adc8" font-weight="700">状态</text>')
    parts.append(f'<text x="150" y="{y}" fill="#a6adc8" font-weight="700">现行 (Unicode)</text>')
    parts.append(f'<text x="355" y="{y}" fill="#a6adc8" font-weight="700">方案 1（经典 Material）</text>')
    parts.append(f'<text x="645" y="{y}" fill="#a6adc8" font-weight="700">方案 2（统一轻框线 Material）</text>')
    parts.append(f'<text x="955" y="{y}" fill="#a6adc8" font-weight="700">TTF 官方名</text>')
    y += 24
    for label, cur, n1, n2, col, gname in tasks:
        parts.append(f'<text x="30" y="{y}" fill="#cdd6f4">{escape(label)}</text>')
        parts.append(f'<text x="150" y="{y}" fill="#cdd6f4">{escape(cur)} 示例任务文本</text>')
        parts.append(f'<text x="355" y="{y}" fill="{col}">{escape(n1)}</text><text x="373" y="{y}" fill="#cdd6f4">任务示例文本（语义色）</text>')
        parts.append(f'<text x="645" y="{y}" fill="{col}">{escape(n2)}</text><text x="663" y="{y}" fill="#cdd6f4">任务示例文本（语义色）</text>')
        parts.append(f'<text x="955" y="{y}" fill="#a6adc8" font-size="12">{escape(gname)}</text>')
        y += 22

    y += 12
    parts.append(section_hdr(y, "2. 表格卡片、媒体占位、代码块、图表与 UI Chrome 细节图标（现行 vs 校验后的 Nerd Font 候选）"))
    y += 34
    items = [
        ("Auto-Cards 顶栏", "▤ 能力维度", "󰓫 能力维度 (md-table)", " 能力维度 (cod-table)", "󰭸 能力维度 (card_text)", "修复 ▤ 缺字撞分号"),
        ("图片占位 [IMG]", "[IMG] 架构图", "󰋩 架构图 (image_out)", "󰋩 IMG 架构图", "󰈟 架构图 (file_img)", "替代原始 ASCII 感"),
        ("嵌入占位 [EMBED]", "[EMBED] UI_LAB", "󰈙 UI_LAB (file_doc)", "󰌹 UI_LAB (link_var)", "󰈙 EMBED UI_LAB", "与文档引用语义一致"),
        ("外链 / 锚点 / 源码", "→ target", "󰏌 外链  󱀫 源码  󰌹 锚点", "󰌹 target (统一链图标)", "→ target (保留箭头)", "底栏悬停与 Links 弹窗"),
        ("代码折行续行符", "↪ wrapped", "󰌑 wrapped (return)", " wrapped (word_wrap)", "↪ wrapped (保留)", "现行 ↪ 已很清晰"),
        ("Frontmatter 顶栏", "▾ YAML frontmatter", " 󰅩 YAML frontmatter", "  YAML frontmatter", " YAML frontmatter", "是否加轻图标"),
        ("LaTeX / Mermaid 栏", "LaTeX / Mermaid", "󰒠 LaTeX  󰒪 Mermaid", "󰡱 LaTeX  󱦜 Mermaid", "纯文字 (零图标)", "sigma/fn + sitemap"),
        ("Code / Diff 标题栏", "rust / diff", "󰅴 rust   diff", "󱀫 rust  󰢪 diff", "纯文字 (零图标)", "代码块顶栏微标"),
        ("底栏与弹窗标题", "/ Find · t Outline", "󰍉 Find · 󰠶 Outline", " Keys · 󰈔 Files", "保持纯快捷键文字", "底栏克制 vs 图标"),
        ("脚注 / Spoiler", "¹ / ░░░", "󰃀 脚注预览 / 󰛑 遮罩", "正文保留 ¹ 与 ░░░", "仅浮窗/底栏加图标", "正文保持零噪声"),
    ]
    parts.append(f'<text x="30" y="{y}" fill="#a6adc8" font-weight="700">位置</text>')
    parts.append(f'<text x="195" y="{y}" fill="#a6adc8" font-weight="700">现行</text>')
    parts.append(f'<text x="375" y="{y}" fill="#a6adc8" font-weight="700">候选 A（推荐）</text>')
    parts.append(f'<text x="610" y="{y}" fill="#a6adc8" font-weight="700">候选 B</text>')
    parts.append(f'<text x="840" y="{y}" fill="#a6adc8" font-weight="700">候选 C（极简保留）</text>')
    parts.append(f'<text x="1045" y="{y}" fill="#a6adc8" font-weight="700">说明</text>')
    y += 24
    for loc, cur, ca, cb, cc, note in items:
        parts.append(f'<text x="30" y="{y}" fill="#89b4fa">{escape(loc)}</text>')
        parts.append(f'<text x="195" y="{y}" fill="#a6adc8">{escape(cur)}</text>')
        parts.append(f'<text x="375" y="{y}" fill="#cdd6f4">{escape(ca)}</text>')
        parts.append(f'<text x="610" y="{y}" fill="#cdd6f4">{escape(cb)}</text>')
        parts.append(f'<text x="840" y="{y}" fill="#a6e3a1">{escape(cc)}</text>')
        parts.append(f'<text x="1045" y="{y}" fill="#a6adc8" font-size="12">{escape(note)}</text>')
        y += 24

    y += 14
    parts.append(section_hdr(y, "3. 全部 15 组 Callout 现有 Nerd Font 图标总览（已全部原生 1 格 + 配套修正后的 Semantic 色槽）"))
    y += 42
    callouts = [
        ("Note", "󰎚", "#89b4fa"), ("Info", "󰋽", "#89b4fa"), ("Abstract", "󰨸", "#89b4fa"), ("Todo", "󰄱", "#89b4fa"),
        ("Tip", "󰌶", "#a6e3a1"), ("Success", "󰄬", "#a6e3a1"), ("Important", "󰓎", "#cba6f7"), ("Example", "󰉹", "#cba6f7"),
        ("Warning", "󰀪", "#f9e2af"), ("Question", "󰘥", "#f9e2af"), ("Caution", "󰳦", "#f38ba8"), ("Danger", "󱐋", "#f38ba8"),
        ("Failure", "󰅖", "#f38ba8"), ("Bug", "󰃤", "#f38ba8"), ("Quote", "󱆨", "#94e2d5"),
    ]
    for idx, (name, ic, col) in enumerate(callouts):
        col_i = idx % 5
        row_i = idx // 5
        cx = 30 + col_i * 238
        cy = y + row_i * 32
        bg_c = mix("#1e1e2e", col, 0.10)
        parts.append(f'<rect x="{cx}" y="{cy - 17}" width="224" height="25" rx="2" fill="{bg_c}"/>')
        parts.append(f'<rect x="{cx}" y="{cy - 17}" width="3" height="25" fill="{col}"/>')
        parts.append(f'<text x="{cx + 12}" y="{cy}" fill="{col}" font-weight="700">{escape(ic)}  {escape(name)}</text>')
    save_svg_png(out_dir, "sheet-c-icons-inventory", w, h, font_stack, "\n".join(parts), scale)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ur.REPO / "target" / "ui-lab" / "review-sheets")
    parser.add_argument("--font", choices=tuple(ur.FONT_STACKS), default="mono")
    parser.add_argument("--scale", type=float, default=2.0)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    ur.warn_missing_nerdfonts(args.font)
    font_stack = ur.FONT_STACKS[args.font]
    render_themes_sheet(args.out, font_stack, args.scale)
    render_fold_sheet(args.out, font_stack, args.scale)
    render_icons_sheet(args.out, font_stack, args.scale)


if __name__ == "__main__":
    main()
