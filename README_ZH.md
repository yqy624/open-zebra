# 🦓 OpenZebra（全场景项目排工期·排人力·排资源 & 斑马级工程网络图纯 Rust 引擎）

<p align="center">
  <a href="./README.md">English</a> · <b>简体中文</b> · <a href="https://yqy666.online/zebra/"><b>🚀 国内秒开云端 .mpp/Excel 转 CAD/PDF 工作台</b></a> · <a href="https://yqy624.github.io/open-zebra/"><b>🌐 GitHub 离线交互台</b></a> · <a href="https://github.com/yqy624/open-zebra/releases"><b>📦 下载单文件版</b></a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/核心引擎-100%25%20Rust-b7410e?style=flat-square&logo=rust" alt="100% Rust">
  <img src="https://img.shields.io/badge/运行时依赖-零依赖%20(免Python%20%2F%20免Java%20%2F%20免浏览器)-0f766e?style=flat-square" alt="零运行时依赖">
  <img src="https://img.shields.io/badge/直读格式-.mpp%20%7C%20.xer%20%7C%20.gzp%20%7C%20.xlsx%20%7C%20.xml%20%7C%20.dxf%20%7C%20.svg%20%7C%20.png-1d4ed8?style=flat-square" alt="直读格式">
  <img src="https://img.shields.io/badge/AI%20生态-原生%20MCP%20%26%20Skill-7c3aed?style=flat-square" alt="MCP">
  <img src="https://img.shields.io/badge/开源协议-AGPL--3.0--only-111827?style=flat-square" alt="AGPL-3.0">
</p>

### 不装 3000 元/年的商业进度软件、MS Project 与 Primavera P6，电脑免装 Python / Java / Chrome：单文件原生二进制毫秒级直读 `.mpp`、P6 `.xer`（原生识别 `GB18030` / `UTF-8`）与 Excel 公式表，1:1 输出施工现场审定版「9 列标准横道图 + 国标 `JGJ/T 121` 红黑双代号时标网络图 + 劳动力动态曲线 + 原生 AutoCAD `.dxf` 图纸」

![OpenZebra 1:1 现场审定标准同轴工程出图](./docs/showcase_combo.png)

---

## 跨设备 MCP 接入

桌面本地调用、QuickAgent 和手机端 Streamable HTTP 的配置见 [接入说明](mcp/README.md)。

## 🎯 核心架构与四大工程杀手锏

1. **100% 纯血 Rust 单文件二进制引擎（零运行时依赖）**：
   - 编译后仅为一个约 **8.6 MB** 的独立原生可执行文件 `open-zebra`（Windows 下为单文件 `open-zebra.exe`），内部直接静态集成了 OLE2 `.mpp` 二进制解析器、Excel 公式解析器、CPM/时标网络拓扑求解器、**`resvg + tiny-skia` 纯内存 300 DPI 高清 PNG 光栅化引擎**（彻底告别后台拉起无头 Chrome 浏览器！）、AutoCAD `.dxf` 矢量绘图器、MCP 服务以及内嵌单文件离线 HTML 工作台。
   - 实测连续回放 28 份真实大型水电/房建工程 `.mpp` 与 `.xlsx` 进度表（不含光栅化）**平均每份全套计算与出图仅需 `45.5 ms`**。
2. **直读微软 Project 二进制 `.mpp` 源文件与 Excel `<f>` 公式工期表**：
   - 无需安装 MS Project 或笨重的 MPXJ Java 环境，纯 Rust 原生手撕 OLE2 复合文档扇区与 `TBkndTask / TBkndCons` 二进制流，自动剔除已删除废弃槽位、完整还原多级 WBS、工程量与 `FS/SS/FF/SF+Lag` 搭接；
   - 智能读取总工手写 Excel 工期表：自动跳过隐藏草稿列（`<col hidden="1"/>`），直接从开始/完成单元格公式（`=F4+1`、`=E3+3`、`=F6+3`）反推真实紧前搭接逻辑链，改一处天数全盘自动顺延联动。
3. **1:1 严苛还原国内审定版施工方案与投标蓝图版式**：
   - **9 列全网格标准横道图**：严格按现场习惯排布 `标识号 | 大纲数字 | 任务名称 | 单位 | 工程量 | 工期 | 开始时间 | 完成时间 | 前置任务`，双层自然日历表头（`年/季/月/日`），正红 `#FF0000` 关键直角横道条、工程正蓝 `#0000FF` 非关键条、纯黑向下三角卡钳分部汇总梁（`┏━━━━┓`）及直角折线搭接箭头（`┐▼` / `┌►`）；
   - **国标 `JGJ/T 121` 纯红黑双代号时标网络图**：纯白底 + 红黑 CAD 蓝图风，严格保证全部实工作与虚工作 `i < j` 拓扑编号、上下镜像双层日历标尺、左侧开工红基准竖线、黑色细正弦自由时差波形线（波峰上方括号标注 `(FF)`）及标准左下角 `图例 + 说明：(1)(2)(3)` 图签框；
   - **原生分图层实心填充 AutoCAD `.dxf` 图纸**：红/蓝/黑横道采用 CAD `SOLID` 实心图元分图层输出，直接用 AutoCAD / 中望 / 浩辰打开合图盖章；
   - **专项施工方案第 3 章直通包**：一键生成锁死 7 列公共表头的《`表3.1-1 施工计划工期表`》与 `resource_bus.json`（严格区分“单班作业面最高同时人数”与“白夜两班制在册总人数”）。
4. **单文件离线 HTML5 交互工作台（U 盘双击即用 · v2.8 升级五大并列行业排期模式 + v2.7 总工级六大旗舰子系统）**：
   - **v2.8 五大平级并列排期板块（排工期 · 排人力 · 排资源全场景覆盖）**：
     - 顶栏一键平级切换 **`🏗️ 工程施工横道图 | 💻 软件/AI研发排期 | 📑 政企招投标与集成 | 🔬 科研课题与立项 | 🏭 通用项目/制造运营`**（支持 `?domain=software` 等参数直达），内置 17 套跨行业拓扑母板，术语表头、工作周制（5天双休/6天单休/7天连续）、资源预算维度（GPU算力卡时/云主机/阶段回款/科研仪器化验费/产线台时）与 `@数字员工` 指令全自动切换，互不干扰；
     - **「排人力/工时」岗位负荷矩阵 + 零延误岗位错峰**：按岗位/角色自动核算累计 **人天（Man-Day）**、**折合人月（Person-Month）** 与分月最高并发人数，支持设定紧缺岗位并发上限红线并一键利用非关键时差（`TF > 0`）零延误错峰排期，同步新增 **「角色泳道图（Roadmap）」** 与各行业立项/技术标标准三表报告。
   - 运行 `open-zebra bundle-html -o OpenZebra.html` 即可从二进制中直接释放出零外部依赖的单文件网页工作台（浏览器端内置 `.mpp`/`.xer`/`.gzp`/`.xlsx` 直读与 `.dxf`/`.gzp`/`.xer`/`.xml` 导出，支持上半区进度条**红/蓝前置逻辑箭头直连显示**、**并列关键线路识别**、单元格直接敲 `1SS+5` 与**单线聚光灯**投屏汇报高亮）；
   - **v2.7 总工级六大硬核扩展**：
     1. **`.gzp` / `.zpet` 开放容器双向互通 + Excel《工程量清单 (BoQ)》16 类专业语义一键智能匹配批量挂量**；
     2. **月度施工强度「一键削峰填谷（零延误资源平滑）」 + 拌合站月产能红线预警 + 混凝土胶凝材料/机制砂/级配碎石/毛料供需平衡自动核算**；
     3. **总控大计划（P6 `.xer` / Project `.mpp`）⇄ 专项施工方案「一键抽 WBS 子网、粗工序一键拆细为 3 道专项施工步序 & 总控里程碑红线卡控」**；
     4. **线性工程「形象进度时空斜率图（`K0+000~...` 桩号-时间图 + 最小安全步距碰撞预警）」 + 「累计完成百分比 S 曲线与最早/最晚香蕉包络图（Banana Curve）」**（同步输出矢量 SVG/PNG/PDF 与 AutoCAD `.dxf` 的 `12_SCURVE_BANANA`、`13_SPACETIME_SLOPE` 图层）；
     5. **`@数字员工` 自然语言改图指令栏 + Agent 增量改期 MCP 工具 (`zebra_mutate_schedule`)**：一句话执行复合改期（如 `国庆停工7天；把二衬工期压缩一半；混凝土月红线设为2200并一键削峰填谷`），实时展示变更前后工期与月峰值对比并支持 `Ctrl+Z` 撤销；
     6. **专项施工方案《第 3 章 + 第 4 章资源配置计划》合册四表直出**：自动联动生成《`表4.1-1 按工种分月劳动力计划表`》《`表4.2-1 主要施工机械设备进退场配置计划表`》《`表4.3-1 主要工程材料及砂石骨料分月进场供应计划表`》《`表4.4-1 测量监控量测及试验检测仪器配置表`》及 `.xlsx` 第四工作表。
   - **工序多资源挂量 + 同轴《主要工程量月度施工强度图》 + 拌合站/机械高峰产能校核**（自动识别或挂载混凝土 `m³`、土石方 `m³`、钢筋钢构 `t`、水泥 `t`、防排水面层 `m²`，按月精准分摊 100% 闭合总工程量，同步输出 Excel 第三工作表、CAD `11_INTENSITY_CHART` 图层与方案《表3.2-1》）；
   - **双代号时标网络图前锋线 + 一键拉直纠偏**、**一级 WBS 分区水平泳道 & 父子网络折叠联动**、**总计划一键截取周计划/月计划及现场派工单**、**国标 `JGJ/T 121` 逻辑体检医生与一键收口**、以及**按目标完工死线以终为始倒排开工日期**（全部支持 `Ctrl+Z` 一键撤销）。

| 国标 `JGJ/T 121` 纯红黑双代号时标网络图 | 原生导出 AutoCAD `.dxf` 经 CAD 引擎打开实测 |
| --- | --- |
| ![双代号时标网络图](./docs/showcase_network.png) | ![CAD DXF 矢量图](./docs/showcase_cad_dxf.png) |

![OpenZebra 交互式工作台](./docs/showcase_workbench.png)

![OpenZebra 跨行业角色泳道路线图与岗位人天矩阵](./docs/showcase_multi_domain_roadmap.png)

---

## ⚡ 安装：丢给任何 AI 工具一句话

把下面这句话复制粘贴给 **Claude Code、Cursor、Codex、Antigravity、QuickAgent、Windsurf 或 Trae**：

```text
https://github.com/yqy624/open-zebra 帮我克隆下载并运行 ./install.sh 编译安装纯 Rust 原生单文件 `open-zebra`，把 `open-zebra mcp` 配置为当前 AI 环境的 MCP 工具；配置完成后，请自动生成一份 600m 隧洞施工总进度计划（包含 1:1 审定版横道图、国标红黑双代号时标网络图、原生 300DPI PNG、AutoCAD .dxf 和施工方案表3.1-1）测试验证并展示结果。
```

### 工作台编辑与出图

直接打开 [单文件工作台](web/open-zebra.html)。草稿保存在当前浏览器的当前页面路径下，重新打开会恢复最近一份。不同项目请分别保存 JSON 备份。撤销和重做支持本次打开后的最近 100 步，快捷键为 Ctrl+Z 和 Ctrl+Y。

在表格内可从当前单元格起粘贴多行数据，可编辑列依次为名称、工程量、工期、前置任务、人数、班次、完成百分比和备注。请先备足行数。删除工序时会解除指向它的前置关系。

在横道图中拖动条身可设置最早开工日，拖两端可修改工期。打开「连接工序」，选择 FS、SS、FF 或 SF，从前置工序横道拖到目标行。关闭连接模式后可继续调日期。

在「施工日历与进度」中选择项目日历。停工区间写作 `2027-03-03~2027-03-04`，单日补班写作 `+2027-03-06`，每条一行，补班优先。自然日工序忽略休息日和停工日。搭接间隔按日历天计算。勾选工效推算后，按工程量除以设备数、单台日产量和效率的乘积，向上取整。每道工序编辑后点「应用」保存。

「保存当前基线」记录已经应用的计划。灰条是基线，绿条为实际，未完工时以状态日期为截止日。偏差按日历天计算，实际日期仅用于跟踪。用工按计划作业日累计，资源上限按单班核对。上述扩展数据使用工作台 JSON 保存，命令行重新排程尚不识别这些设置。

「图纸设置 / PDF」支持 A0 至 A4、横纵方向和图签。单独的横道图支持按行分页并重复表头。其他视图整图一页。在系统打印框中选择保存为 PDF。

命令行可将已导出的 SVG 转为单页横向矢量 PDF，默认 A3。请确保本机有中文字体。

```bash
open-zebra pdf 施工进度横道图.svg --paper A3 -o 施工进度横道图.pdf
```

开发时安装 Playwright 和 Chromium 后运行 `node tests/workbench.cjs` 验证工作台。可用环境变量 `CHROMIUM` 指定浏览器路径。

### 命令行快速上手

```bash
git clone https://github.com/yqy624/open-zebra.git
cd open-zebra
./install.sh

# 1. 按五大工程工艺母板（tunnel 抽蓄隧洞 | pit 深基坑 | building 房建高支模 | steel 钢构厂房 | road 市政道路）一键出全套 12 个交付文件
open-zebra template --type tunnel --name "某抽水蓄能电站进厂交通洞施工总进度计划" --length 600 --start 2027-03-01 --out-dir ./out

# 2. 直接导入任意 MS Project (.mpp/.xml)、Excel (.xlsx/.xls/.csv) 或进度表 PDF -> 原生 300DPI PNG + SVG + AutoCAD .dxf + 表3.1-1
open-zebra import ./施工总进度计划.mpp --out-dir ./out

# 3. 从单文件二进制直接导出免安装离线 HTML 工作台（拷入 U 盘在任何会议室电脑双击即用）
open-zebra bundle-html -o ./OpenZebra-斑马级双图进度工作台.html

# 4. 启动标准 MCP stdio 服务或本地 Studio HTTP 服务
open-zebra mcp
open-zebra serve --port 18945

# 5. 运行 Rust 全量集成测试与 Clippy 零告警静态检查
cargo test
cargo clippy --all-targets -- -D warnings
```

---

## 📜 开源协议与商业定制服务

本项目采用 **`AGPL-3.0-only`**（GNU Affero General Public License v3.0）开源协议（详见 [LICENSE](./LICENSE)）。工程师个人、施工项目部与开源社区可完全免费离线使用与二次开发。

如需 **闭源商业软件内嵌授权（双许可商业授权）**、**复杂大型工程双代号时标网络图与 AutoCAD 附图定制编排**、或 **企业私有化 AI 施工方案 / Agent 自动化工具定制开发**，欢迎通过 [GitHub Issues](https://github.com/yqy624/open-zebra/issues) 或发送邮件至 **`861909924@qq.com`** 联系。
