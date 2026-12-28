# 🦓 OpenZebra（开源斑马级工程进度计划引擎）

[English](./README.md) | **简体中文**

### 不装 3000 元/年的商业进度软件和 MS Project，免联网免登录：Excel 丢进去或一句话让 AI 直接排工期，一键生成「分部分项横道图 + 国标双代号时标网络图 + 劳动力动态曲线 + 原生 AutoCAD `.dxf` 图纸」

**100% 本地离线运行 · Python/JS 零第三方依赖 · 单 HTML 拷入 U 盘会议室双击投屏 · 原生支持 MCP 与 AI 施工方案直通闭合**

![OpenZebra 三图同轴工程出图实测](./docs/showcase_combo.png)

---

## 🎯 解决施工现场与总工排工期的 4 大真痛点

1. **MS Project `.mpp` 源文件与 Excel 公式表拖进去一键变“活计划”**：
   无需安装 MS Project 或 200MB Java 运行时，**纯零依赖直接解析二进制 `.mpp` 源文件**（自动过滤已删槽位、还原多级 WBS、工程量与 `FS/SS/FF/SF+Lag` 搭接）以及带公式的 Excel 工期表（`=F4+1`、`=E3+3`）、`.xls`、`.csv`、进度表 `.pdf`！改前面任意一层天数，后面上百道工序自动顺延联动。
2. **像 MS Project / Excel 一样直接在单元格敲 `1SS+5`**：
   拒绝像 P6 那样点进繁琐详情弹窗填依赖——直接在表格前置列敲 `1`、`2SS+5`、`3FS-2`、`4FF+3`，按 `Enter` 自动跳下一行并毫秒级重绘双图；支持 `Alt + ←/→` 多级 WBS 大纲升降级自动包络汇总。
3. **单线聚光灯（Path Spotlight）投屏汇报不眼花**：
   除了默认双红线高亮**关键线路**，鼠标点击任意工序序号或图上箭线，立刻高亮它的**全部上游紧前链 + 全部下游影响链**，其余无关工序自动半透明暗化，开会投屏汇报清清楚楚。
4. **真正能进正式《施工组织设计 / 危大专项方案》与 AutoCAD 的硬核交付物**：
   - **原生分图层 AutoCAD `.dxf` 矢量图纸**（图层分明：国标图框层、时间标尺层、红色双线关键线路层、普通工序层、青色自由时差水平波形线层、虚工作虚箭线层、圆圈节点层、绿色劳动力曲线层——不装商业进度软件，直接用 AutoCAD / 中望 / 浩辰打开合图盖章！）；
   - **300 DPI 高清 PNG / 无损 SVG / A3 横向 PDF**（自带国标会签图签栏，插进 Word 方案放大不糊）；
   - **MS Project 标准 `.xml`（MSPDI）与多工作表 `.xlsx`** 双向无损导入导出；
   - **施工方案第 3 章直通包**：一键输出锁死 7 列公共表头的《`表3.1-1 施工计划工期表`》+ `resource_bus.json`（严格区分“单班作业面最高同时人数”与“白夜两班制在册总人数”，杜绝方案评审穿帮）。

| 双代号时标网络图（`①→②` 拓扑节点 + 波形线自由时差 + 双红线关键主线） | 原生导出 AutoCAD `.dxf` 经 CAD 引擎直接打开实测 |
| --- | --- |
| ![双代号时标网络图实测](./docs/showcase_network.png) | ![CAD DXF 矢量图实测](./docs/showcase_cad_dxf.png) |

![OpenZebra 交互式工作台实测](./docs/showcase_workbench.png)

---

## ⚡ 安装：丢给任何 AI 工具一句话

把下面这句话复制粘贴给 **Claude Code、Cursor、Codex、Antigravity、QuickAgent、Windsurf 或 Trae**：

```text
https://github.com/yqy624/open-zebra 帮我克隆下载并运行 ./install.sh，把 `open-zebra mcp` 配置为当前 AI 环境的 MCP 工具（或 CLI 技能）；配置完成后，请自动生成一份 600m 隧洞施工总进度计划（包含三图同轴高清 PNG、双代号时标网络图、AutoCAD .dxf 和施工方案表3.1-1）测试验证并告诉我怎么用。
```

### 命令行与离线单文件用法

```bash
git clone https://github.com/yqy624/open-zebra.git
cd open-zebra
./install.sh

# 1. 按五大工程工艺母板（tunnel 抽蓄隧洞 | pit 深基坑 | building 房建高支模 | steel 钢构厂房 | road 市政道路）一键排期出全套图
open-zebra template --type tunnel --name "某抽水蓄能电站交通洞施工总进度计划" --length 600 --start 2027-03-01 --out-dir ./out

# 2. 把任意工程 Excel (.xlsx/.xls/.csv)、MS Project (.xml) 或进度表 PDF 自动链逻辑并转为双图 + CAD .dxf + 方案表3.1-1
open-zebra import ./我的工期表.xlsx --out-dir ./out

# 3. 导出独立单文件 HTML 工作台（零后端依赖，拷进 U 盘在任何没装软件的会议室电脑双击即用！）
open-zebra bundle-html -o ./OpenZebra-斑马级双图进度工作台.html

# 4. 运行自动化回归测试
python3 tests/test_open_zebra.py
```

---

## 📜 开源协议

本项目采用 **`AGPL-3.0-only`**（GNU Affero General Public License v3.0）开源协议（详见 [LICENSE](./LICENSE)）。工程师个人、施工项目部与开源社区可完全免费离线使用与二次开发；如需闭源商业软件集成或企业私有化商业授权，请通过 [GitHub Issues](https://github.com/yqy624/open-zebra/issues) 联系。
