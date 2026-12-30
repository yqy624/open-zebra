---
name: open-zebra
description: 开源斑马级施工进度计划与网络图纯 Rust 引擎（OpenZebra v2.6）。当用户或施工方案编制任务需要排施工工期、把 MS Project (.mpp/.xml)、Oracle Primavera P6 (.xer，原生识别 GB18030/UTF-8 及 RT_Mat 材料工程量) 或 Excel (.xlsx) 转为 1:1 审定版横道图或国标 JGJ/T 121 红黑双代号时标网络图（带 WBS 分区泳道、父子网络折叠联动、前锋线绘制与一键拉直纠偏、国标逻辑体检与一键收口、周/月计划截取、按完工死线倒排计划、并列关键线路识别、波形线自由时差、虚工作、红线关键线路）、工序挂混凝土/土石方/钢筋工程量并生成同轴《主要工程量月度施工强度分布图》与拌合站/主力机械高峰配置校核、绘制同轴劳动力动态分布曲线、导出原生 AutoCAD .dxf 与 A0~A4 矢量 PDF 施工附图、或输出施工方案第3章《表3.1-1 施工计划工期表》与《表3.2-1 主要工程量月度施工强度及高峰产能配置表》时调用。
---

# OpenZebra · 工程进度计划与双代号时标网络图技能（100% 纯 Rust 单文件引擎 v2.6）

## 核心能力（零运行时依赖确定性引擎）

1. **1:1 现场审定版一表四图同轴输出（支持 WBS 分区泳道、父子网络折叠与月度施工强度图）**：同一自然日历时间标尺同步生成 **9 列标准分部分项横道图（双环里程碑标识、并列关键线路统计） + 国标 `JGJ/T 121` 红黑双代号时标网络图（`①→②` 拓扑节点、一级 WBS 分区水平泳道、父子网络收拢/展开联动、水平波形线自由时差 `(FF)`、虚箭线虚工作、红线关键线路） + 下部同轴《劳动力动态分布曲线图》 + 同轴《主要工程量月度施工强度分布图》**。
2. **工序多资源挂量、按月精准分摊叠加与拌合站/主力机械高峰配置校核（v2.6 新增）**：自动识别或为单道工序同时挂载混凝土（`m³`）、土石方（`m³`）、钢筋钢构（`t`）、水泥灌浆（`t`）及防排水面层（`m²`）等多维工程量，严格按工作周与节假日有效作业天按月分摊叠加（各月之和 100% 闭合等于总工程量），按 `1.15` 不均衡系数自动校核高峰月混凝土拌合站与主力机械最低配置台套数。
3. **Project `.mpp`、Primavera P6 `.xer` 与 Excel 公式表双向互通**：纯 Rust 单文件二进制原生直读 **MS Project 二进制 `.mpp`** / `.xml`、**Oracle Primavera P6 `.xer`（自动识别中文 `GB18030` 与 `UTF-8`，完整解析与导出 `PROJWBS` / `TASK` / `TASKPRED` / `CALENDAR` / `RSRC` / `TASKRSRC` 含 `RT_Mat` 材料资源）**、工程 Excel `.xlsx` / `.xls` / `.csv`（自动跳过隐藏辅助列并解析 `=F4+1`、`=E3+3` 单元格公式）及进度表 `.pdf`；若原表未填前置关系，自动推导补齐 `FS` 与 `SS+Lag` 逻辑链。
4. **斑马级现场五大动态管控工作流**：
   - **双代号网络图前锋线 + 一键「拉直前锋线」动态纠偏**：在横道图、双代号时标网络图及导出的 AutoCAD `.dxf`（`10_FRONTLINE` 图层）同步绘制红色前锋线与偏差标注，支持按检查日剩余工期一键拉直前锋线并推演竣工顺延与关键线路转移；
   - **WBS 分区泳道化显示 & 父子网络折叠联动**：多区段网络图按分部自动划分独立水平泳道，折叠表格分部即可将子网络同步收拢为高层汇报父网络；
   - **总计划一键截取「周计划 / 月计划」及现场派工单**：自动按周/月时间窗口裁切放大版期间横道图 SVG，测算本期作业天数、工程量占比与高峰班组人数并导出 Markdown 派工单；
   - **国标 `JGJ/T 121` 网络图逻辑体检医生 & 一键收口**：自动检测断头无紧后工作、悬空多起点工作、大幅负搭接与冗余传递前置，一键补齐竣工收口里程碑并精简冗余边；
   - **以终为始 · 按目标竣工死线一键「倒排开工」**：保持工序工期与拓扑不变，考虑周休与节假日停工日历精准反推最晚必须进场开工日期。
5. **全格式无浏览器原生工程交付导出（含矢量 PDF、AutoCAD `.dxf` 与双向 Primavera P6 `.xer` / MS Project `.xml`）**：一次调用通过内置 `resvg` 与 `svg2pdf` 纯内存直接生成 `300DPI 高清 PNG`（免 Chrome/浏览器，直插 Word 施工方案）、**`A0~A4` 单页横向矢量 `.pdf` 图纸**、无损 `SVG`、**原生分图层实心填充 AutoCAD `.dxf` 矢量图纸（含 `11_INTENSITY_CHART` 月度强度图层）**、**双向互通 `Primavera P6 .xer` 与 `MS Project .xml`**、三工作表 `Excel .xlsx`（含月度施工强度与资源配置表）、以及锁死 7 列公共表头的施工方案第 3 章 **`表3.1-1 施工计划工期表`** + **`表3.2-1 主要工程量月度施工强度及高峰产能配置表`** 与 `resource_bus.json`。
6. **单文件交互工作台高级编辑**：支持上半区进度条红/蓝前置逻辑箭头直连显示、100 步 `Ctrl+Z / Ctrl+Y` 撤销重做、Excel 多行粘贴、画布直接拖拽横道条调开工日/工期与拖拽连线（`FS / SS / FF / SF`）、施工停工/补班日历与设备工效推算、基线保存与实际进度偏差对比、以及 `A0~A4` 带图签多页重复表头 PDF 打印。

## 调用方式

### 方式 1：MCP 工具调用（若已挂载 `open-zebra` MCP）
- `zebra_generate_from_template`：按工艺母板（`tunnel` 抽蓄/隧洞钻爆、`pit` 深基坑、`building` 房建高支模、`steel` 钢结构厂房、`road` 市政道路管网）+ 主控规模自动排期出全套图；
- `zebra_import_and_convert`：把用户的 `.mpp` / `.xer` / `.xlsx` / `.csv` / `.xml` / `.pdf` 一键转为双图 + `.dxf` + 方案第 3 章表格；
- `zebra_build_custom_schedule`：按图纸提取的真实分部分项工序列表（支持 `level` 多级 WBS、`numeric_qty` + `productivity` 工效算工期、`1SS+5` 搭接速记）确定性排期出全套图。

### 方式 2：CLI 命令行直调（原生 Rust 单文件 `open-zebra`）
```bash
# 1. 按工艺母板排期并输出全套交付物（SVG + 原生 300DPI PNG + AutoCAD .dxf + .xlsx + Project .xml + 表3.1-1.md）
open-zebra template --type tunnel --name "XX隧洞施工总进度计划" --length 850 --start 2027-03-01 --out-dir ./schedule_out

# 2. 把任意 MS Project .mpp/.xml 或 Excel 工期表自动补链并转为双图与 CAD .dxf
open-zebra import ./施工总进度计划.mpp --out-dir ./schedule_out

# 3. 将导出的 SVG 等比排入 A0~A4 横向图幅生成单页矢量 PDF（默认 A3）
open-zebra pdf ./schedule_out/XX隧洞施工总进度计划_施工进度横道图.svg --paper A3 -o ./schedule_out/施工进度横道图_A3.pdf

# 4. 从自定义 JSON 生成全套图纸
open-zebra export ./project.json --out-dir ./schedule_out --view combo

# 5. 从二进制内直接释放出可拷入 U 盘免安装双击使用的单文件离线工作台 HTML
open-zebra bundle-html -o ./OpenZebra-进度计划工作台.html
```
