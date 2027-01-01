---
name: open-zebra
description: 全场景项目排工期·排人力·排资源与五大行业从业者痛点求解纯 Rust 引擎（OpenZebra v2.9）。支持五大平级并列排期领域及专属痛点工具箱（①工程施工横道图、国标 JGJ/T 121 双代号时标网络图、AutoCAD .dxf、冬雨季降效折减与 TIA 工期索赔举证；②软件研发与 AI 智能体排期、PERT 三点估时 P85 承诺上线日与双周 Sprint 容量；③政企招投标与系统集成、★防废标体检、一键暗标无痕脱敏与资质社保联动总表；④科研课题申报立项、年均12人月形审红线校验与目标相关性预算说明书；⑤通用项目/制造排产/运营活动、BOM齐套门禁死线、紧急插单冲击沙盘与 T-N 倒计时作战表）。支持 MS Project (.mpp/.xml)、Oracle P6 (.xer)、斑马 (.gzp)、Excel (.xlsx)、Mermaid 甘特 (.mmd)、Jira/飞书敏捷 (.csv) 与日历提醒 (.ics) 互通及白盒可解释错峰决策日志。
---

# OpenZebra · 全场景项目排期（排工期·排人力·排资源）与五大行业痛点求解引擎（纯 Rust v2.9）

## 核心能力（1 个确定性调度底座 + 5 大平级并列行业模式 & 专属一线痛点工具箱）

0. **五大平级并列排期模式 + 从业者一线痛点工具箱（v2.9 新增，`domain` 参数、`zebra_domain_toolkit` 与顶栏一键切换）**：
   - `construction`（**工程施工横道图**）：内置**冬雨季/高温露天工效折减** + **TIA 工期延误索赔冲击推演与关键线路转移举证计算书**；
   - `software`（**软件/AI研发排期**）：5天双休，7大研发岗位人天/人月与 GPU 算力预算，内置 **PERT 三点估时校准（扣除站会/CR有效专注度） + P50/P85 高置信度承诺上线日 + 双周 Sprint 故事点容量规划**；
   - `integration`（**政企招投标与系统集成**）：内置 **技术标 `★` 实质性工期/试运行防废标体检 + 一键暗标无痕脱敏 + 拟派团队驻场人天/高项PMP/CISP/HCIE资质证书与近6个月社保佐证联动总表**；
   - `research`（**科研课题与立项**）：内置 **国自然/纵向课题“年均 12 人月形审初筛红线 & PI 投入下限”校验 + 紧扣“目标相关性”的直接经费分项测算依据说明书**；
   - `general`（**通用项目/制造排产/运营**）：内置 **BOM 物料/审批最晚齐套锁单日门禁 + 紧急插单（Rush Order）无损交期冲击沙盘 + `T-N`（`T-45d .. T-0 D-Day`）贴墙倒计时作战表**；
   - **跨生态无缝互通 + 白盒可解释错峰日志**：双向支持 GitHub/飞书/Notion/Obsidian **`Mermaid gantt` (`.mmd`)** 语法导入导出、**Jira/飞书项目/禅道敏捷看板 `.csv`**、**`.ics` 日历里程碑提醒**，并在岗位错峰/资源削峰时输出逐条透明的**白盒可解释决策日志**。

1. **1:1 现场审定版全视图同轴输出**：同一时间标尺同步生成 **9 列标准横道图 + 国标 `JGJ/T 121` 红黑双代号时标网络图 + 角色泳道路线图（`roadmap`） + 下部同轴《劳动力/并发人力动态曲线图》 + 同轴《月度资源/算力/预算强度图》 + 线性工程《形象进度时空斜率图》 + 《累计完成百分比 S 曲线与最早/最晚香蕉包络图》**。
2. **《工程量清单 (BoQ)》智能匹配挂量、月度强度「一键削峰填谷」与砂石骨料平衡核算**。
3. **Project `.mpp`、Primavera P6 `.xer`（自动识别 `GB18030` / `UTF-8`）、斑马 `.gzp`、Excel 公式表与 Mermaid `.mmd` 双向互通**。
4. **总控大计划 ⇄ 专项施工方案「一键抽子网 · 工序拆细 · 总控节点红线卡控」**。
5. **`@数字员工` 自然语言增量改图引擎 & 现场五大动态管控工作流**（前锋线纠偏、WBS 分区泳道 & 父子折叠、周/月计划截取、逻辑体检医生、以终为始倒排开工日）。
6. **全格式无浏览器工程交付**：纯内存生成 `300DPI PNG`、`A0~A4` 矢量 `.pdf`、无损 `SVG`、**原生分图层 AutoCAD `.dxf`**、`P6 .xer` / `Project .xml` / `.gzp` / `.mmd` / `.ics` / `敏捷 .csv`、四工作表 `Excel .xlsx` 及施工方案第 3/4 章六表或各行业立项/技术标三表计划书。

## 调用方式

### 方式 1：MCP 工具调用（7 个原生工具）
- `zebra_generate_from_template`：按五大领域 17 套母板 + 主控规模自动排期并导出全套图纸、Mermaid/ICS/CSV 与计划书；
- `zebra_import_and_convert`：把 `.mpp` / `.xer` / `.gzp` / `.xlsx` / `.csv` / `.mmd` / `.xml` / `.pdf` 一键转为全套视图 + `.dxf` + 计划书；
- `zebra_build_custom_schedule`：按自定义任务列表确定性排期出全套图；
- `zebra_mutate_schedule`：对已有进度计划执行自然语言复合改期或白盒零延误削峰/错峰；
- `zebra_extract_subschedule`：从总控大计划按 WBS 抽取专项子计划并锁定总控红线；
- `zebra_attach_boq`：将 Excel/CSV《工程量清单 (BoQ)》智能语义匹配挂入进度计划；
- `zebra_domain_toolkit`：调用五大领域从业者一线痛点专用引擎（`weather_derating` | `claim_tia` | `software_pert_sprint` | `bidding_audit` | `blind_bid` | `research_grant_audit` | `rush_order_countdown`）。

### 方式 2：CLI 命令行直调（原生 Rust 单文件 `open-zebra`）
```bash
open-zebra template --domain software --type ai_agent --out-dir ./schedule_out
open-zebra import ./roadmap.mmd --out-dir ./schedule_out
open-zebra tool zebra_domain_toolkit --args-json '{"input_file":"./schedule_out/企业级大模型智能体_AI_Agent_与_RAG_知识库平台研发交付排期.json","action":"software_pert_sprint","apply_changes":true,"out_dir":"./pert_out"}'
open-zebra bundle-html -o ./OpenZebra-全场景项目排期工作台.html
```
