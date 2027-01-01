# 数学字体与 Kitty 预览

默认使用纯 Rust 字符网格。公式可在 SSH、tmux 和无头输出中阅读，不要求安装 Python 或图形终端。

## 特殊字母缺字

优先在**显示终端所在的机器**配置覆盖 U+1D400–U+1D7FF 的数学字体，例如 STIX Two Math。若无法控制客户端字体，可以运行以下命令。

```sh
zmd --math-glyphs portable examples/math-preview.md
```

`portable` 在解析成功的行内和块级公式中把 `𝛁`、`𝟙`、`𝒩` 简化为 `∇`、`1`、`N`。公式中的 `ℝ`、上下标、正文、代码和 Markdown 源文件保持原样。不同数学字母可能因此显示为同一个字母，阅读依赖字形区分变量的文档时使用默认的 `unicode` 模式，或用 `s` 查看块级源码。

## Kitty 中查看放大公式

仅在本地 Kitty 中，选择一个包含 Matplotlib 和 Pillow 的可信 Python 3 环境。运行以下命令后，在公式块上按 Enter。预览保留可选择的文字，在其下方留白中绘制图片。按 `s` 切换源码，按 Esc 返回正文。

```sh
python3 -I -c 'import matplotlib, PIL'
zmd --kitty-math examples/math-preview.md
```

也可以把下列选项分别写入 `config.toml`。

```toml
math_glyphs = "portable"
kitty_math = true
```

图片只在 `TERM=xterm-kitty` 且存在 `KITTY_WINDOW_ID` 时尝试。SSH、tmux、screen、禁用颜色、非 RGB 主题、源码视图和无头输出均保留文本。预览空间不足、绘制超时、缺少依赖或不支持的语法同样保留文本。公式使用 [Matplotlib MathText](https://matplotlib.org/stable/users/explain/text/mathtext.html) 的语法子集，不执行 LaTeX 程序。图片不参与复制、搜索或光标定位。

渲染器从 PATH 中的绝对目录查找 `python3`，以 `-I` 隔离运行内置脚本。每次最多保留一个子进程，源文本经标准输入传递，限制为 4096 字节。切换公式或退出时回收子进程。只向终端写入[Kitty 协议](https://sw.kovidgoyal.net/kitty/graphics-protocol/)的分块 base64 PNG 数据，并按本进程的图片 ID 删除预览。
