//! AI / Rule-Driven Construction Topology Templates & Auto-Logic Linker.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Value};

use crate::models::{HolidayRange, ProjectMeta, ScheduleProject, ScheduleTask};
use crate::util::{fmt_g, parse_date, py_round};

pub fn generate_from_engineering_template(
    template_id: &str,
    project_name: &str,
    start_date: &str,
    main_length_m: f64,
    contract_limit_days: i32,
    include_spring_festival_stop: bool,
) -> ScheduleProject {
    let tid = if template_id.trim().is_empty() {
        "tunnel".to_string()
    } else {
        template_id.trim().to_lowercase()
    };
    let mut holidays = Vec::new();
    if include_spring_festival_stop {
        holidays.push(HolidayRange {
            name: "春节停工休假".to_string(),
            start_date: "2027-02-06".to_string(),
            end_date: "2027-02-16".to_string(),
            skip_work: true,
        });
    }

    let mut inferred_domain = "construction";
    let (pname, rows): (String, Vec<Value>) = if matches!(
        tid.as_str(),
        "ai_agent" | "software" | "llm" | "rag" | "软件" | "智能体"
    ) {
        inferred_domain = "software";
        let pn = if project_name.is_empty() {
            "企业级大模型智能体与 RAG 知识库平台研发交付排期".to_string()
        } else {
            project_name.to_string()
        };
        let rows = vec![
            json!({"name":"一、需求立项、架构设计与环境底座","level":1,"duration":0}),
            json!({"name":"业务场景调研、PRD冻结与评测集基线构建","level":2,"duration":6,"quantity":"18个场景","role":"产品/PM","workers":3,"resources":[{"category":"rd_budget","name":"需求调研与数据标注预算","unit":"万元","quantity":6.0}]}),
            json!({"name":"交互原型与智能体多模态工作台 UI/UX 设计","level":2,"duration":8,"quantity":"24张高保真","predecessors":"2SS+2","role":"UI/UX设计","workers":2,"resources":[{"category":"rd_budget","name":"设计组件与体验测试","unit":"万元","quantity":4.0}]}),
            json!({"name":"K8s训练推理集群部署与CI/CD流水线搭建","level":2,"duration":5,"quantity":"2套集群","predecessors":"2SS+1","role":"DevOps运维","workers":2,"equipment":"8×H800算力节点","resources":[{"category":"cloud_env","name":"容器云与向量库集群","unit":"实例·天","quantity":120},{"category":"gpu_hours","name":"基座环境压测算力","unit":"卡时","quantity":160}]}),
            json!({"name":"架构评审与研发准入里程碑","level":2,"duration":0,"milestone":true,"predecessors":"2, 3, 4"}),
            json!({"name":"二、核心引擎、RAG检索与前后端并行研发","level":1,"duration":0}),
            json!({"name":"多源文档解析、混合检索(RAG)与重排管线开发","level":2,"duration":14,"quantity":"6类解析器","predecessors":"5","role":"AI算法","workers":4,"resources":[{"category":"gpu_hours","name":"Embedding与重排微调算力","unit":"卡时","quantity":960},{"category":"rd_budget","name":"模型研发与语料清洗","unit":"万元","quantity":18.0}]}),
            json!({"name":"Tool-Calling智能体编排网关与权限审计后端","level":2,"duration":15,"quantity":"32个API","predecessors":"5","role":"后端架构","workers":4,"resources":[{"category":"cloud_env","name":"微服务联调环境","unit":"实例·天","quantity":180},{"category":"rd_budget","name":"后端核心服务研发","unit":"万元","quantity":16.0}]}),
            json!({"name":"流式对话工作台、溯源卡片与管理后台前端开发","level":2,"duration":14,"quantity":"16个模块","predecessors":"3, 7SS+3","role":"前端研发","workers":3,"resources":[{"category":"rd_budget","name":"前端工作台研发","unit":"万元","quantity":12.0}]}),
            json!({"name":"领域垂类SFT微调与幻觉护栏对齐评测","level":2,"duration":10,"quantity":"准确率≥92%","predecessors":"7SS+5","role":"AI算法","workers":3,"resources":[{"category":"gpu_hours","name":"SFT微调与批量评测卡时","unit":"卡时","quantity":1280}]}),
            json!({"name":"三、全链路集成联调、安全压测与灰度上线","level":1,"duration":0}),
            json!({"name":"前后端与大模型网关全链路联调及缺陷收敛","level":2,"duration":8,"quantity":"P0缺陷清零","predecessors":"8, 9, 10","role":"后端架构","workers":4,"resources":[{"category":"cloud_env","name":"全链路预发环境","unit":"实例·天","quantity":160}]}),
            json!({"name":"高并发压力测试、越狱红蓝对抗与安全漏扫","level":2,"duration":7,"quantity":"500并发QPS","predecessors":"12SS+2","role":"测试QA","workers":3,"resources":[{"category":"gpu_hours","name":"峰值并发压测算力","unit":"卡时","quantity":420}]}),
            json!({"name":"生产环境灰度发布、监控告警接入与正式上线里程碑","level":2,"duration":4,"quantity":"v1.0正式版","predecessors":"12, 13","role":"DevOps运维","workers":2,"resources":[{"category":"cloud_env","name":"生产高可用集群","unit":"实例·天","quantity":120}]}),
            json!({"name":"项目正式投产交付验收（里程碑）","level":2,"duration":0,"milestone":true,"predecessors":"14"}),
        ];
        (pn, rows)
    } else if matches!(tid.as_str(), "saas_product" | "saas" | "mobile_app") {
        inferred_domain = "software";
        let is_app = tid == "mobile_app";
        let pn = if project_name.is_empty() {
            if is_app {
                "跨端移动 App 客户端架构重构与双端灰度发布排期".to_string()
            } else {
                "企业级 SaaS 协同业务平台敏捷迭代研发排期".to_string()
            }
        } else {
            project_name.to_string()
        };
        let rows = vec![
            json!({"name":"一、产品规划与体验设计阶段","level":1,"duration":0}),
            json!({"name":"用户旅程梳理、MVP范围界定与需求规格评审","level":2,"duration":5,"quantity":"12个史诗故事","role":"产品/PM","workers":2,"resources":[{"category":"rd_budget","name":"产品规划预算","unit":"万元","quantity":4.0}]}),
            json!({"name":"设计系统Token规范与核心业务流交互视觉稿","level":2,"duration":7,"quantity":"35个页面","predecessors":"2SS+2","role":"UI/UX设计","workers":2,"resources":[{"category":"rd_budget","name":"UI设计投入","unit":"万元","quantity":5.0}]}),
            json!({"name":"二、双周敏捷冲刺研发（Sprint 1 ~ Sprint 3）","level":1,"duration":0}),
            json!({"name":"多租户账户权限、计费订阅与核心领域模型后端","level":2,"duration":12,"quantity":"28个接口","predecessors":"2","role":"后端架构","workers":4,"resources":[{"category":"cloud_env","name":"开发联调云主机","unit":"实例·天","quantity":140},{"category":"rd_budget","name":"后端冲刺研发","unit":"万元","quantity":14.0}]}),
            json!({"name":"核心工作台、报表看板与交互组件前端实现","level":2,"duration":14,"quantity":"22个视图","predecessors":"3, 5SS+3","role":"前端研发","workers":4,"resources":[{"category":"rd_budget","name":"前端冲刺研发","unit":"万元","quantity":14.0}]}),
            json!({"name":"第三方支付/消息通知/开放Webhook集成开发","level":2,"duration":8,"quantity":"5套SDK","predecessors":"5SS+5","role":"后端架构","workers":2,"resources":[{"category":"rd_budget","name":"三方接口采购与联调","unit":"万元","quantity":6.0}]}),
            json!({"name":"自动化回归测试套件编写与全端兼容性测试","level":2,"duration":9,"quantity":"320条用例","predecessors":"6SS+4, 7","role":"测试QA","workers":3,"resources":[{"category":"cloud_env","name":"自动化测试矩阵环境","unit":"实例·天","quantity":110}]}),
            json!({"name":"三、UAT验收、数据割接与生产上线","level":1,"duration":0}),
            json!({"name":"种子客户UAT试用体验走查与性能专项调优","level":2,"duration":5,"quantity":"首屏<1.2s","predecessors":"6, 8","role":"前端研发","workers":3}),
            json!({"name":"生产集群蓝绿部署、监控大盘配置与正式发版","level":2,"duration":3,"quantity":"SLA 99.9%","predecessors":"10","role":"DevOps运维","workers":2,"resources":[{"category":"cloud_env","name":"生产K8s与CDN节点","unit":"实例·天","quantity":90}]}),
            json!({"name":"正式商业化上线里程碑","level":2,"duration":0,"milestone":true,"predecessors":"11"}),
        ];
        (pn, rows)
    } else if matches!(
        tid.as_str(),
        "smart_campus" | "integration" | "xinchuang_mig" | "data_gov" | "招投标" | "政企"
    ) {
        inferred_domain = "integration";
        let pn = if project_name.is_empty() {
            match tid.as_str() {
                "xinchuang_mig" => "政企核心系统信创国产化迁移适配与等保三级测评交付计划".to_string(),
                "data_gov" => "政务大数据治理中台建设、历史数据迁入与试运行验收计划".to_string(),
                _ => "政企智慧园区软硬件系统集成、驻场部署与验收总体进度计划".to_string(),
            }
        } else {
            project_name.to_string()
        };
        let rows = vec![
            json!({"name":"一、项目启动、驻场勘察与深化设计","level":1,"duration":0}),
            json!({"name":"项目开工启动会、现场机房网络勘察与需求基线确认","level":2,"duration":7,"quantity":"1套勘察报告","role":"项目管理PMO","workers":3,"resources":[{"category":"milestone_pay","name":"合同首付款(30%)拨付","unit":"万元","quantity":90.0},{"category":"onsite_seat","name":"前期驻场调研投入","unit":"人天","quantity":21}]}),
            json!({"name":"总体实施方案、网络拓扑与软硬件深化设计评审","level":2,"duration":10,"quantity":"深化蓝图6册","predecessors":"2SS+3","role":"解决方案架构师","workers":3,"resources":[{"category":"onsite_seat","name":"架构深化驻场人天","unit":"人天","quantity":30}]}),
            json!({"name":"深化设计专家评审通过（里程碑）","level":2,"duration":0,"milestone":true,"predecessors":"3"}),
            json!({"name":"二、软硬件采购到货、定制开发与集成部署","level":1,"duration":0}),
            json!({"name":"服务器/存储/网络安全设备排产采购、到货开箱验货","level":2,"duration":18,"quantity":"46台套设备","predecessors":"4","role":"硬件网络集成组","workers":4,"resources":[{"category":"hw_batch","name":"核心服务器与网络安防设备","unit":"台/套","quantity":46},{"category":"milestone_pay","name":"设备到货验收款(30%)","unit":"万元","quantity":90.0}]}),
            json!({"name":"业务应用定制研发、统一身份认证与遗留系统接口开发","level":2,"duration":24,"quantity":"18个子模块","predecessors":"4","role":"定制研发与数据组","workers":6,"resources":[{"category":"onsite_seat","name":"定制开发与数据治理投入","unit":"人天","quantity":144}]}),
            json!({"name":"机房设备上架加电、虚拟化云底座与数据库集群部署","level":2,"duration":10,"quantity":"3套高可用集群","predecessors":"6","role":"硬件网络集成组","workers":4,"resources":[{"category":"hw_batch","name":"终端与采集网关安装","unit":"台/套","quantity":28}]}),
            json!({"name":"历史业务数据清洗迁入与跨部门系统现场联调","level":2,"duration":12,"quantity":"1200万条数据","predecessors":"7, 8SS+4","role":"现场驻场实施组","workers":5,"resources":[{"category":"onsite_seat","name":"现场联调驻场投入","unit":"人天","quantity":60}]}),
            json!({"name":"三、等保测评、用户培训、试运行与初终验","level":1,"duration":0}),
            json!({"name":"第三方软件功能性能测试与网络安全等保三级测评整改","level":2,"duration":10,"quantity":"测评报告2份","predecessors":"9","role":"测试与等保安全组","workers":3,"resources":[{"category":"milestone_pay","name":"初验款(30%)节点","unit":"万元","quantity":90.0}]}),
            json!({"name":"管理员与业务骨干分批实操培训及上线切换演练","level":2,"duration":5,"quantity":"培训120人次","predecessors":"11SS+4","role":"培训与售后运维组","workers":3}),
            json!({"name":"系统上线30天稳定试运行保障与竣工文档归档移交","level":2,"duration":24,"quantity":"零重大故障","predecessors":"11, 12","role":"培训与售后运维组","workers":2,"resources":[{"category":"onsite_seat","name":"试运行驻场保障","unit":"人天","quantity":48},{"category":"milestone_pay","name":"终验尾款(10%)结算","unit":"万元","quantity":30.0}]}),
            json!({"name":"项目终验签字移交（里程碑）","level":2,"duration":0,"milestone":true,"predecessors":"13"}),
        ];
        (pn, rows)
    } else if matches!(
        tid.as_str(),
        "nsfc_topic" | "research" | "univ_ent_joint" | "thesis_capstone" | "科研" | "课题"
    ) {
        inferred_domain = "research";
        let pn = if project_name.is_empty() {
            match tid.as_str() {
                "univ_ent_joint" => "校企产学研联合研发专项课题攻关、样机研制与示范验证计划".to_string(),
                "thesis_capstone" => "硕博学位课题文献调研、核心算法实验验证与论文答辩进度计划".to_string(),
                _ => "纵向科研课题全周期理论建模、实验攻关、成果产出与结题计划".to_string(),
            }
        } else {
            project_name.to_string()
        };
        let rows = vec![
            json!({"name":"一、立项开题、文献综述与实验平台搭建","level":1,"duration":0}),
            json!({"name":"国内外前沿文献系统调研、技术路线论证与开题报告","level":2,"duration":15,"quantity":"开题报告1份","role":"课题负责人(PI)","workers":2,"resources":[{"category":"compute_test_fund","name":"文献数据库与学术调研费","unit":"万元","quantity":2.5}]}),
            json!({"name":"实验传感器/测试仪器采购标定与多源基准数据集采集","level":2,"duration":22,"quantity":"数据集10万样本","predecessors":"2SS+5","role":"硕士生实验组","workers":4,"resources":[{"category":"equip_fund","name":"精密采集仪器与测试台架","unit":"万元","quantity":24.0},{"category":"compute_test_fund","name":"样本采集与表征化验费","unit":"万元","quantity":6.5}]}),
            json!({"name":"课题开题论证通过（里程碑）","level":2,"duration":0,"milestone":true,"predecessors":"2, 3"}),
            json!({"name":"二、核心机理建模、关键算法攻关与对比实验","level":1,"duration":0}),
            json!({"name":"子课题一：核心机理理论建模与数学收敛性推导","level":2,"duration":25,"quantity":"理论模型1套","predecessors":"4","role":"核心科研骨干","workers":2,"resources":[{"category":"paper_patent","name":"SCI/EI高水平理论论文投稿","unit":"项","quantity":1}]}),
            json!({"name":"子课题二：关键算法架构设计与大规模算力仿真训练","level":2,"duration":30,"quantity":"性能提升≥18%","predecessors":"4, 6SS+6","role":"博士生攻关组","workers":3,"resources":[{"category":"compute_test_fund","name":"高性能GPU算力租用与仿真","unit":"万元","quantity":12.0},{"category":"paper_patent","name":"核心发明专利申请与顶会论文","unit":"项","quantity":2}]}),
            json!({"name":"多工况消融对比实验、误差敏感性分析与参数鲁棒性标定","level":2,"duration":20,"quantity":"实验报告3份","predecessors":"7SS+12","role":"硕士生实验组","workers":3,"resources":[{"category":"compute_test_fund","name":"多批次材料测试化验加工费","unit":"万元","quantity":8.0}]}),
            json!({"name":"中期检查考核达标（里程碑）","level":2,"duration":0,"milestone":true,"predecessors":"6, 7, 8"}),
            json!({"name":"三、原型系统研制、应用示范验证与结题验收","level":1,"duration":0}),
            json!({"name":"软硬件原型系统集成封装、软件著作权登记与现场示范测试","level":2,"duration":22,"quantity":"原型样机1套","predecessors":"9","role":"博士生攻关组","workers":3,"resources":[{"category":"equip_fund","name":"样机封装试制组件费","unit":"万元","quantity":9.0},{"category":"paper_patent","name":"软件著作权与行业标准草案","unit":"项","quantity":2}]}),
            json!({"name":"科技查新、经费决算审计、研究总报告撰写与结题答辩验收","level":2,"duration":14,"quantity":"结题总报告","predecessors":"11","role":"课题负责人(PI)","workers":3,"resources":[{"category":"compute_test_fund","name":"结题鉴定、版面与学术会议费","unit":"万元","quantity":4.0}]}),
            json!({"name":"科研课题正式结题验收（里程碑）","level":2,"duration":0,"milestone":true,"predecessors":"12"}),
        ];
        (pn, rows)
    } else if matches!(
        tid.as_str(),
        "mfg_order" | "general" | "product_launch" | "org_rollout" | "制造" | "运营" | "通用"
    ) {
        inferred_domain = "general";
        let pn = if project_name.is_empty() {
            match tid.as_str() {
                "product_launch" => "年度战略新品发布会暨全渠道整合营销战役筹备执行排期".to_string(),
                "org_rollout" => "企业新业务单元筹建、供应链跑通与首批客户交付落地排期".to_string(),
                _ => "制造业定制装备订单工艺设计、BOM采购、车间排产与FAT交付计划".to_string(),
            }
        } else {
            project_name.to_string()
        };
        let rows = vec![
            json!({"name":"一、订单立项、方案策划与BOM工艺冻结","level":1,"duration":0}),
            json!({"name":"项目目标对齐、预算排期立项与跨部门职责分工确认","level":2,"duration":4,"quantity":"立项章程1份","role":"项目统筹PMO","workers":2,"resources":[{"category":"op_budget","name":"启动与前期策划预算","unit":"万元","quantity":5.0}]}),
            json!({"name":"技术工艺图纸深化 / 核心方案视觉定稿与BOM清单锁定","level":2,"duration":8,"quantity":"BOM清单86项","predecessors":"2","role":"设计/工艺组","workers":3,"resources":[{"category":"op_budget","name":"研发打样与设计制作费","unit":"万元","quantity":12.0}]}),
            json!({"name":"二、供应链采购备料与核心产线/执行并行推进","level":1,"duration":0}),
            json!({"name":"长周期核心元器件/主物料询价锁单、催交与来料IQC检验","level":2,"duration":14,"quantity":"120套齐套","predecessors":"3SS+3","role":"采购供应链组","workers":3,"resources":[{"category":"material_kit","name":"核心BOM物料与组件批次","unit":"套","quantity":120},{"category":"op_budget","name":"供应链物料采购款","unit":"万元","quantity":38.0}]}),
            json!({"name":"工装夹具准备、首件试制验证与主产线分批排产装配","level":2,"duration":16,"quantity":"主力产线2条","predecessors":"5SS+6","role":"生产制造/执行组","workers":8,"resources":[{"category":"machine_hours","name":"主力数控与总装产线台时","unit":"台时","quantity":640},{"category":"material_kit","name":"辅材与包装套件领用","unit":"套","quantity":120}]}),
            json!({"name":"配套宣传物料制作、渠道预热排期与客户交付现场准备","level":2,"duration":10,"quantity":"全渠道矩阵","predecessors":"5SS+4","role":"市场宣发/交付组","workers":4,"resources":[{"category":"op_budget","name":"渠道投放与物流准备金","unit":"万元","quantity":18.0}]}),
            json!({"name":"三、全检测试/全流程彩排与正式交付复盘","level":1,"duration":0}),
            json!({"name":"成品72h老化联调测试 / 出厂FAT品控检验与问题闭环","level":2,"duration":6,"quantity":"良率≥99.5%","predecessors":"6","role":"品控/彩排验收组","workers":3,"resources":[{"category":"machine_hours","name":"老化检测台架占用","unit":"台时","quantity":160}]}),
            json!({"name":"正式发运交付 / 活动落地执行及项目经营核算复盘","level":2,"duration":5,"quantity":"100%履约","predecessors":"7, 9","role":"市场宣发/交付组","workers":4,"resources":[{"category":"op_budget","name":"交付结算与复盘尾款","unit":"万元","quantity":8.0}]}),
            json!({"name":"项目圆满交付收官（里程碑）","level":2,"duration":0,"milestone":true,"predecessors":"10"}),
        ];
        (pn, rows)
    } else if matches!(
        tid.as_str(),
        "tunnel" | "pumped_storage" | "cavern" | "隧洞" | "抽水蓄能"
    ) {
        let len_m = if main_length_m > 0.0 {
            main_length_m
        } else {
            600.0
        };
        let exc_days = ((len_m / 2.6).ceil() as i32).max(15);
        let sup_lag = (exc_days / 15).clamp(3, 6);
        let lining_days = ((len_m / 9.0).ceil() as i32).max(12);
        let lining_lag = (exc_days / 3).max(12);
        let len_s = fmt_g(len_m);
        let pn = if project_name.is_empty() {
            format!(
                "抽水蓄能/交通隧洞（主洞 {}m）开挖支护与衬砌施工进度计划",
                len_s
            )
        } else {
            project_name.to_string()
        };
        let rows = vec![
            json!({"name":"一、施工准备与洞口工程","level":1,"duration":0}),
            json!({"name":"施工测量控制网复测与临建风水电布置","level":2,"duration":10,"quantity":"1项","workers":14,"shifts":1,"equipment":"全站仪/空压机站"}),
            json!({"name":"洞口边仰坡截水沟与分层刷坡喷锚支护","level":2,"duration":12,"quantity":"2850m²","predecessors":"2FS-3","workers":20,"shifts":1,"equipment":"湿喷台车1台","resources":[{"category":"earthwork","name":"洞口明挖土石方","unit":"m³","quantity":6400},{"category":"concrete","name":"边坡喷射混凝土","unit":"m³","quantity":430},{"category":"waterproof_surface","name":"边坡挂网喷锚面","unit":"m²","quantity":2850}]}),
            json!({"name":"洞口超前大管棚施作与套拱混凝土浇筑","level":2,"duration":9,"quantity":"42根×30m","predecessors":"3","workers":16,"shifts":2,"equipment":"管棚钻机2台","resources":[{"category":"rebar_steel","name":"Φ108管棚钢管及工字钢","unit":"t","quantity":68},{"category":"concrete","name":"套拱C25模筑混凝土","unit":"m³","quantity":260},{"category":"cement_grout","name":"超前管棚注浆水泥","unit":"t","quantity":95}]}),
            json!({"name":"进洞条件联合验收（里程碑）","level":2,"duration":0,"milestone":true,"predecessors":"4"}),
            json!({"name":"二、主洞钻爆掘进与初期支护（白夜两班平行流水）","level":1,"duration":0}),
            json!({"name":"主洞上台阶光面爆破掘进出渣","level":2,"duration":exc_days,"quantity":format!("{}m", len_s),"numeric_qty":len_m,"unit":"m","productivity":2.6,"predecessors":"5","workers":24,"shifts":2,"equipment":"三臂凿岩台车1台+侧卸装载机","resources":[{"category":"earthwork","name":"主洞钻爆洞挖石方","unit":"m³","quantity":py_round(len_m * 72.0)}]}),
            json!({"name":"初期支护（系统锚杆+钢筋网+湿喷混凝土平行跟进）","level":2,"duration":exc_days,"quantity":format!("{}m", len_s),"predecessors":format!("7SS+{}", sup_lag),"workers":16,"shifts":2,"equipment":"混凝土湿喷机械手1台","note":"滞后掌子面平行施作","resources":[{"category":"concrete","name":"初支C25湿喷混凝土","unit":"m³","quantity":py_round(len_m * 6.5)},{"category":"rebar_steel","name":"系统锚杆及钢筋网片","unit":"t","quantity":py_round(len_m * 0.28)},{"category":"cement_grout","name":"初支喷砼及锚杆水泥","unit":"t","quantity":py_round(len_m * 2.6)}]}),
            json!({"name":"Ⅳ/Ⅴ类围岩段钢拱架安装与随机预应力锚索","level":2,"duration":(exc_days / 2).max(10),"quantity":format!("{}m", py_round(len_m * 0.35)),"predecessors":format!("7SS+{}", sup_lag + 4),"workers":14,"shifts":2,"equipment":"锚索钻机2台","resources":[{"category":"rebar_steel","name":"I18型钢拱架及锚索钢绞线","unit":"t","quantity":py_round(len_m * 0.32)}]}),
            json!({"name":"主洞全线贯通里程碑","level":2,"duration":0,"milestone":true,"predecessors":"7, 8, 9"}),
            json!({"name":"三、仰拱填充、防排水与二衬台车模筑混凝土","level":1,"duration":0}),
            json!({"name":"仰拱开挖浇筑与仰拱回填层流水推进","level":2,"duration":lining_days,"quantity":format!("{}m", len_s),"predecessors":format!("7SS+{}", lining_lag),"workers":18,"shifts":2,"equipment":"仰拱栈桥1座","resources":[{"category":"earthwork","name":"仰拱扩挖清底石方","unit":"m³","quantity":py_round(len_m * 11.0)},{"category":"concrete","name":"仰拱及C20填充混凝土","unit":"m³","quantity":py_round(len_m * 8.2)},{"category":"rebar_steel","name":"仰拱主筋制作安装","unit":"t","quantity":py_round(len_m * 0.22)}]}),
            json!({"name":"环纵向盲管与EVA防水板铺设焊接","level":2,"duration":lining_days,"quantity":format!("{}m²", py_round(len_m * 18.0)),"predecessors":"12SS+6","workers":12,"shifts":1,"equipment":"爬焊机4台","resources":[{"category":"waterproof_surface","name":"EVA复合防水板及土工布","unit":"m²","quantity":py_round(len_m * 18.0)}]}),
            json!({"name":"液压钢模台车二次衬砌混凝土浇筑与养护","level":2,"duration":lining_days + 5,"quantity":format!("{}m", len_s),"numeric_qty":len_m,"unit":"m","productivity":9.0,"predecessors":"13SS+5","workers":22,"shifts":2,"equipment":"12m液压衬砌台车1台","resources":[{"category":"concrete","name":"二衬C30防水模筑混凝土","unit":"m³","quantity":py_round(len_m * 12.0)},{"category":"rebar_steel","name":"二衬环纵向钢筋制安","unit":"t","quantity":py_round(len_m * 0.85)},{"category":"cement_grout","name":"二衬混凝土胶凝水泥","unit":"t","quantity":py_round(len_m * 4.2)}]}),
            json!({"name":"四、回填固结灌浆、监测消缺与分部验收","level":1,"duration":0}),
            json!({"name":"拱顶回填灌浆与无损雷达检测","level":2,"duration":12,"quantity":format!("{}m", len_s),"predecessors":"14FS+7","workers":10,"shifts":1,"equipment":"灌浆泵2台+地质雷达","note":"二衬养护达龄期后进场","resources":[{"category":"cement_grout","name":"拱顶回填灌浆水泥","unit":"t","quantity":py_round(len_m * 0.35)}]}),
            json!({"name":"洞内路面电缆沟施工、场地清理及专项竣工验收","level":2,"duration":10,"quantity":"1项","predecessors":"16","workers":16,"shifts":1,"resources":[{"category":"concrete","name":"洞内C35砼路面及电缆沟","unit":"m³","quantity":py_round(len_m * 1.8)}]}),
            json!({"name":"隧洞工程完工移交（里程碑）","level":2,"duration":0,"milestone":true,"predecessors":"17"}),
        ];
        (pn, rows)
    } else if matches!(tid.as_str(), "pit" | "deep_pit" | "基坑" | "深基坑") {
        let pn = if project_name.is_empty() {
            "深基坑围护桩、内支撑与分层土方开挖专项施工进度计划".to_string()
        } else {
            project_name.to_string()
        };
        let rows = vec![
            json!({"name":"一、测量放线与止水围护桩施工","level":1,"duration":0}),
            json!({"name":"场地平整、地下管线物探及导墙施工","level":2,"duration":7,"quantity":"340m","workers":14,"shifts":1,"resources":[{"category":"concrete","name":"导墙C20混凝土","unit":"m³","quantity":210}]}),
            json!({"name":"三轴水泥土搅拌桩止水帷幕施工","level":2,"duration":16,"quantity":"340延米","predecessors":"2SS+3","workers":18,"shifts":2,"equipment":"三轴搅拌桩机1台","resources":[{"category":"cement_grout","name":"止水帷幕42.5级水泥","unit":"t","quantity":1420}]}),
            json!({"name":"钻孔灌注围护排桩施工","level":2,"duration":20,"quantity":"168根","predecessors":"3SS+4","workers":24,"shifts":2,"equipment":"旋挖钻机2台","resources":[{"category":"concrete","name":"围护桩水下C30混凝土","unit":"m³","quantity":2680},{"category":"rebar_steel","name":"灌注桩钢筋笼","unit":"t","quantity":310}]}),
            json!({"name":"冠梁及挡土墙钢筋混凝土施工与养护","level":2,"duration":10,"quantity":"340m","predecessors":"4","workers":18,"shifts":1,"resources":[{"category":"concrete","name":"冠梁C30混凝土","unit":"m³","quantity":540},{"category":"rebar_steel","name":"冠梁钢筋","unit":"t","quantity":62}]}),
            json!({"name":"二、疏干降水与分层分块土方开挖支撑","level":1,"duration":0}),
            json!({"name":"坑内管井成井及预降水运行（地下水位降至坑底以下1m）","level":2,"duration":10,"quantity":"22口井","predecessors":"4SS+10","workers":8,"shifts":2}),
            json!({"name":"第一层土方开挖至第一道支撑底标高","level":2,"duration":8,"quantity":"18500m³","predecessors":"5FS+5, 7","workers":16,"shifts":2,"equipment":"挖机3台+渣土车"}),
            json!({"name":"第一道钢筋混凝土内支撑浇筑及养护达80%强度","level":2,"duration":12,"quantity":"420m³","predecessors":"8SS+3","workers":26,"shifts":1,"resources":[{"category":"concrete","name":"内支撑C35混凝土","unit":"m³","quantity":420},{"category":"rebar_steel","name":"内支撑主筋","unit":"t","quantity":58}]}),
            json!({"name":"第二层土方分段盆式开挖及人工清底至设计基底","level":2,"duration":11,"quantity":"24000m³","predecessors":"9FS+5","workers":20,"shifts":2,"equipment":"长臂挖机2台"}),
            json!({"name":"基坑开挖到底验槽里程碑","level":2,"duration":0,"milestone":true,"predecessors":"10"}),
            json!({"name":"三、基底垫层、防水底板与换撑拆撑","level":1,"duration":0}),
            json!({"name":"随挖随浇C20素混凝土垫层及砖胎膜砌筑","level":2,"duration":6,"quantity":"3600m²","predecessors":"10SS+4","workers":18,"shifts":1,"resources":[{"category":"concrete","name":"基底C20素砼垫层","unit":"m³","quantity":540}]}),
            json!({"name":"地下室底板防水卷材铺贴与大体积底板浇筑","level":2,"duration":14,"quantity":"4300m³","predecessors":"11, 13","workers":38,"shifts":2,"equipment":"汽车天泵2台","resources":[{"category":"concrete","name":"大体积底板C35P8混凝土","unit":"m³","quantity":4300},{"category":"rebar_steel","name":"底板钢筋制安","unit":"t","quantity":460},{"category":"waterproof_surface","name":"底板SBS防水卷材","unit":"m²","quantity":3600}]}),
            json!({"name":"负二层结构及传力带换撑施工、内支撑静力切割拆除","level":2,"duration":15,"quantity":"1项","predecessors":"14FS+7","workers":22,"shifts":1,"equipment":"绳锯切割机3台","resources":[{"category":"concrete","name":"换撑传力带混凝土","unit":"m³","quantity":680}]}),
            json!({"name":"深基坑安全封底移交里程碑","level":2,"duration":0,"milestone":true,"predecessors":"15"}),
        ];
        (pn, rows)
    } else if matches!(tid.as_str(), "steel" | "plant" | "钢结构" | "厂房") {
        let pn = if project_name.is_empty() {
            "工业钢结构厂房基础、主刚架吊装与围护机电施工进度计划".to_string()
        } else {
            project_name.to_string()
        };
        let rows = vec![
            json!({"name":"一、独立基础与地脚螺栓预埋","level":1,"duration":0}),
            json!({"name":"测量轴网测设与独立基础土方开挖垫层","level":2,"duration":8,"quantity":"36座基础","workers":16,"shifts":1,"resources":[{"category":"earthwork","name":"独立基础基坑土方开挖","unit":"m³","quantity":2450},{"category":"concrete","name":"基础C15素砼垫层","unit":"m³","quantity":145}]}),
            json!({"name":"独立基础钢筋绑扎、高精度地脚螺栓模具预埋及浇筑","level":2,"duration":14,"quantity":"680m³","predecessors":"2SS+3","workers":26,"shifts":1,"resources":[{"category":"concrete","name":"独立基础C30混凝土","unit":"m³","quantity":680},{"category":"rebar_steel","name":"基础钢筋及地脚螺栓","unit":"t","quantity":76}]}),
            json!({"name":"基础回填夯实与柱底二次找平交接验收","level":2,"duration":7,"quantity":"36座","predecessors":"3FS+3","workers":14,"shifts":1,"resources":[{"category":"earthwork","name":"基础土方分层回填","unit":"m³","quantity":1680}]}),
            json!({"name":"二、主钢构吊装与高强螺栓终拧焊接","level":1,"duration":0}),
            json!({"name":"钢柱、柱间支撑及行车梁首跨标准框架吊装校正","level":2,"duration":12,"quantity":"480t","predecessors":"4","workers":22,"shifts":1,"equipment":"50t汽车吊2台"}),
            json!({"name":"大跨度屋面钢梁拼装双机抬吊与高强螺栓初终拧","level":2,"duration":14,"quantity":"560t","predecessors":"6SS+4","workers":26,"shifts":1,"equipment":"80t汽车吊2台+登高车4台"}),
            json!({"name":"屋面檩条、隅撑、系杆次结构安装及焊缝无损探伤","level":2,"duration":10,"quantity":"210t","predecessors":"7SS+5","workers":18,"shifts":1}),
            json!({"name":"主体钢结构封顶验收（里程碑）","level":2,"duration":0,"milestone":true,"predecessors":"7, 8"}),
            json!({"name":"三、防火防腐涂装、金属屋墙面围护与地坪机电","level":1,"duration":0}),
            json!({"name":"钢构件现场补漆与薄型防火涂料喷涂","level":2,"duration":11,"quantity":"12500m²","predecessors":"9","workers":16,"shifts":1}),
            json!({"name":"屋面双层保温压型彩钢板及天沟虹吸排水安装","level":2,"duration":12,"quantity":"8600m²","predecessors":"11SS+3","workers":20,"shifts":1}),
            json!({"name":"墙面彩钢板包边、采光带与电动卷帘门窗安装","level":2,"duration":10,"quantity":"6200m²","predecessors":"12SS+4","workers":18,"shifts":1}),
            json!({"name":"厂房金刚砂耐磨地坪浇筑切缝与防雷接地机电调试","level":2,"duration":14,"quantity":"8400m²","predecessors":"12SS+5","workers":24,"shifts":2,"equipment":"激光整平机1台","resources":[{"category":"concrete","name":"耐磨地坪C30细石混凝土","unit":"m³","quantity":1680},{"category":"waterproof_surface","name":"金刚砂耐磨地坪面层","unit":"m²","quantity":8400}]}),
            json!({"name":"厂房整体竣工联合验收（里程碑）","level":2,"duration":0,"milestone":true,"predecessors":"13, 14"}),
        ];
        (pn, rows)
    } else if matches!(tid.as_str(), "road" | "municipal" | "市政" | "道路") {
        let len_m = if main_length_m > 0.0 {
            main_length_m
        } else {
            1200.0
        };
        let len_s = fmt_g(len_m);
        let pn = if project_name.is_empty() {
            format!(
                "市政道路改造及雨污水管网工程（全长 {}m）分段流水进度计划",
                len_s
            )
        } else {
            project_name.to_string()
        };
        let rows = vec![
            json!({"name":"一、交通导改与旧路破除清表","level":1,"duration":0}),
            json!({"name":"交安封闭围挡、交通导改标识及地下管线探沟核查","level":2,"duration":5,"quantity":format!("{}m", len_s),"workers":14,"shifts":1}),
            json!({"name":"旧路面铣刨破除及外运消纳","level":2,"duration":8,"quantity":format!("{}m²", py_round(len_m * 14.0)),"predecessors":"2SS+2","workers":18,"shifts":1,"equipment":"铣刨机1台+破碎锤2台","resources":[{"category":"earthwork","name":"旧路破除铣刨外运","unit":"m³","quantity":py_round(len_m * 2.8)},{"category":"waterproof_surface","name":"旧路面铣刨面积","unit":"m²","quantity":py_round(len_m * 14.0)}]}),
            json!({"name":"二、地下雨污水管网与路基分层回填","level":1,"duration":0}),
            json!({"name":"污水管道沟槽开挖支护、管道铺设及闭水试验","level":2,"duration":16,"quantity":format!("{}m", len_s),"predecessors":"3SS+3","workers":22,"shifts":1,"equipment":"挖机2台+25t吊车","resources":[{"category":"earthwork","name":"污水管沟槽开挖及回填","unit":"m³","quantity":py_round(len_m * 8.5)},{"category":"concrete","name":"污水管座及检查井混凝土","unit":"m³","quantity":py_round(len_m * 0.65)}]}),
            json!({"name":"雨水管道及检查井砌筑、中粗砂分层回填压实","level":2,"duration":14,"quantity":format!("{}m", len_s),"predecessors":"5SS+5","workers":20,"shifts":1,"resources":[{"category":"earthwork","name":"雨水管沟槽开挖及回填","unit":"m³","quantity":py_round(len_m * 6.2)},{"category":"concrete","name":"雨水检查井垫层及盖板砼","unit":"m³","quantity":py_round(len_m * 0.45)}]}),
            json!({"name":"路床整形碾压与弯沉检测交验","level":2,"duration":8,"quantity":format!("{}m²", py_round(len_m * 15.0)),"predecessors":"5, 6","workers":14,"shifts":1,"equipment":"22t振动压路机2台"}),
            json!({"name":"三、水稳基层、路缘石与沥青面层摊铺","level":1,"duration":0}),
            json!({"name":"两层5%水泥稳定碎石基层摊铺碾压与7天保湿养生","level":2,"duration":14,"quantity":format!("{}m²", py_round(len_m * 15.0)),"predecessors":"7","workers":20,"shifts":1,"equipment":"水稳摊铺机2台","resources":[{"category":"cement_grout","name":"水稳基层水泥用量","unit":"t","quantity":py_round(len_m * 0.68)},{"category":"waterproof_surface","name":"两层水稳基层摊铺","unit":"m²","quantity":py_round(len_m * 15.0)}]}),
            json!({"name":"花岗岩侧平石安砌与人行道透水砖铺装","level":2,"duration":12,"quantity":format!("{}m", py_round(len_m * 2.0)),"predecessors":"9SS+5","workers":24,"shifts":1,"resources":[{"category":"concrete","name":"路缘石靠背C20混凝土","unit":"m³","quantity":py_round(len_m * 0.35)},{"category":"waterproof_surface","name":"人行道透水砖铺装","unit":"m²","quantity":py_round(len_m * 4.5)}]}),
            json!({"name":"透层封层喷洒及粗细粒式改性沥青混凝土摊铺","level":2,"duration":7,"quantity":format!("{}m²", py_round(len_m * 14.0)),"predecessors":"9FS+7","workers":26,"shifts":1,"equipment":"沥青摊铺机2台+双钢轮压路机","note":"水稳基层7d养护期满摊铺"}),
            json!({"name":"热熔交通标线施划、路灯调试及竣工放行（里程碑）","level":2,"duration":4,"predecessors":"10, 11","workers":12,"shifts":1}),
        ];
        (pn, rows)
    } else {
        let pn = if project_name.is_empty() {
            "房建主体结构、高支模现浇混凝土与二次结构装修总进度计划".to_string()
        } else {
            project_name.to_string()
        };
        let rows = vec![
            json!({"name":"一、地下室及基础工程","level":1,"duration":0}),
            json!({"name":"桩基检测、承台地梁砖胎膜及底板钢筋绑扎","level":2,"duration":12,"quantity":"2600m²","workers":32,"shifts":1,"resources":[{"category":"rebar_steel","name":"承台地梁及底板钢筋","unit":"t","quantity":385},{"category":"concrete","name":"承台垫层混凝土","unit":"m³","quantity":280}]}),
            json!({"name":"地下室底板混凝土浇筑及地下室墙柱顶板施工","level":2,"duration":18,"quantity":"3100m³","predecessors":"2","workers":45,"shifts":2,"equipment":"塔吊2台+地泵1台","resources":[{"category":"concrete","name":"地下室底板及墙顶板C35砼","unit":"m³","quantity":3100},{"category":"rebar_steel","name":"地下室墙柱顶板钢筋","unit":"t","quantity":290}]}),
            json!({"name":"正负零结构交接及地下室外墙防水回填","level":2,"duration":10,"quantity":"1项","predecessors":"3","workers":22,"shifts":1,"resources":[{"category":"waterproof_surface","name":"地下室外墙防水卷材","unit":"m²","quantity":2150},{"category":"earthwork","name":"肥槽分层素土回填","unit":"m³","quantity":3400}]}),
            json!({"name":"二、地上主体结构标准层流水施工","level":1,"duration":0}),
            json!({"name":"1～5层主体框架/剪力墙满堂架支模、钢筋与混凝土流水","level":2,"duration":30,"quantity":"5层×6d/层","predecessors":"4SS+4","workers":58,"shifts":1,"equipment":"塔吊2台+施工电梯","resources":[{"category":"concrete","name":"1~5层主体C35/C30混凝土","unit":"m³","quantity":4200},{"category":"rebar_steel","name":"1~5层主体框架剪力墙钢筋","unit":"t","quantity":520}]}),
            json!({"name":"6～10层主体框架结构流水施工与高支模专家验收段","level":2,"duration":30,"quantity":"5层×6d/层","predecessors":"6","workers":58,"shifts":1,"resources":[{"category":"concrete","name":"6~10层主体及高支模混凝土","unit":"m³","quantity":4100},{"category":"rebar_steel","name":"6~10层主体钢筋制安","unit":"t","quantity":505}]}),
            json!({"name":"屋面构架层浇筑及主体结构封顶里程碑","level":2,"duration":0,"milestone":true,"predecessors":"7"}),
            json!({"name":"三、二次砌体、屋面防水与内外装修机电穿插","level":1,"duration":0}),
            json!({"name":"加气块二次结构砌筑构造柱（提前穿插流水）","level":2,"duration":28,"quantity":"1800m³","predecessors":"6FS+10","workers":30,"shifts":1,"note":"主体验收分段穿插","resources":[{"category":"concrete","name":"构造柱圈梁过梁细石砼","unit":"m³","quantity":320},{"category":"cement_grout","name":"砌筑专用砂浆水泥","unit":"t","quantity":260}]}),
            json!({"name":"机电消防风管水电主干管桥架预埋安装","level":2,"duration":32,"quantity":"全楼","predecessors":"10SS+5","workers":26,"shifts":1,"resources":[{"category":"rebar_steel","name":"消防水电镀锌钢管及桥架","unit":"t","quantity":96}]}),
            json!({"name":"屋面保温找坡防水卷材及刚性保护层施工","level":2,"duration":14,"quantity":"1450m²","predecessors":"8","workers":16,"shifts":1}),
            json!({"name":"内外墙抹灰、外墙保温真石漆及门窗幕墙安装","level":2,"duration":26,"quantity":"16800m²","predecessors":"10, 12SS+4","workers":36,"shifts":1}),
            json!({"name":"室内精装地砖吊顶、电梯水电联调与消防专项竣工验收","level":2,"duration":18,"quantity":"1项","predecessors":"11, 13","workers":28,"shifts":1}),
            json!({"name":"竣工备案移交（里程碑）","level":2,"duration":0,"milestone":true,"predecessors":"14"}),
        ];
        (pn, rows)
    };

    let prof = crate::domain_profiles::get_domain_profile(inferred_domain);
    let meta = ProjectMeta {
        domain: inferred_domain.to_string(),
        project_name: pname,
        owner_unit: prof.owner_label.to_string(),
        supervision_unit: prof.supervision_label.to_string(),
        builder_unit: prof.builder_label.to_string(),
        drawing_no: match inferred_domain {
            "software" => "RD-PLAN-01".to_string(),
            "integration" => "BID-IMP-01".to_string(),
            "research" => "RES-TOPIC-01".to_string(),
            "general" => "PM-SCHED-01".to_string(),
            _ => "施组-进度-01".to_string(),
        },
        start_date: if start_date.trim().is_empty() {
            "2027-03-01".to_string()
        } else {
            start_date.trim().to_string()
        },
        workweek_days: prof.default_workweek,
        contract_limit_days,
        holidays,
        ..ProjectMeta::default()
    };
    let tasks = rows
        .iter()
        .enumerate()
        .map(|(i, r)| ScheduleTask::from_json(r, i + 1))
        .collect();
    ScheduleProject { meta, tasks }
}

const PARALLEL_KEYWORDS: &[(&str, &str, i32)] = &[
    ("开挖", "支护", 3),
    ("掘进", "支护", 3),
    ("掘进", "初期支护", 3),
    ("止水帷幕", "灌注桩", 4),
    ("围护桩", "降水", 5),
    ("仰拱", "防水", 5),
    ("防水", "衬砌", 4),
    ("二次衬砌", "灌浆", 7),
    ("水稳", "沥青", -7),
    ("砌筑", "机电", 5),
    ("砌筑", "水电", 5),
    ("屋面板", "墙面板", 3),
    ("彩钢", "地坪", 4),
];

pub fn auto_link_bare_tasks(
    tasks: &mut [ScheduleTask],
    parsed_dates: Option<&[(String, String)]>,
    explicit_durations: Option<&[bool]>,
) -> usize {
    if tasks.len() <= 1 {
        return 0;
    }

    let mut is_summary = vec![false; tasks.len()];
    for i in 0..(tasks.len() - 1) {
        if tasks[i + 1].level > tasks[i].level {
            is_summary[i] = true;
        }
    }

    let leaf_indices: Vec<usize> = (0..tasks.len()).filter(|&i| !is_summary[i]).collect();
    if leaf_indices.len() <= 1 {
        return 0;
    }

    let existing_links = leaf_indices
        .iter()
        .filter(|&&i| !tasks[i].predecessors.trim().is_empty())
        .count();
    let mut linked_count = 0usize;

    let mut has_valid_dates = false;
    let mut non_empty_starts = Vec::new();
    if let Some(p_dates) = parsed_dates {
        if p_dates.len() == tasks.len() {
            for &i in &leaf_indices {
                if !p_dates[i].0.is_empty() {
                    non_empty_starts.push(p_dates[i].0.clone());
                }
            }
            let uniq: HashSet<&String> = non_empty_starts.iter().collect();
            has_valid_dates =
                non_empty_starts.len() >= 2.max(leaf_indices.len() / 2) && uniq.len() >= 2;
        }
    }

    if has_valid_dates {
        let p_dates = parsed_dates.unwrap();
        let base_dt = non_empty_starts
            .iter()
            .map(|s| parse_date(s, None))
            .min()
            .unwrap();
        let mut starts: HashMap<usize, i32> = HashMap::new();
        let mut ends: HashMap<usize, i32> = HashMap::new();
        let mut dated_leaves: Vec<usize> = Vec::new();

        for &idx in &leaf_indices {
            let (s_raw, e_raw) = &p_dates[idx];
            if s_raw.is_empty() {
                continue;
            }
            dated_leaves.push(idx);
            let sd = parse_date(s_raw, Some(base_dt));
            let s_off = ((sd - base_dt).num_days() as i32).max(0);
            starts.insert(idx, s_off);
            let has_exp_dur = explicit_durations
                .and_then(|ed| ed.get(idx))
                .copied()
                .unwrap_or(false);
            if !tasks[idx].milestone && !has_exp_dur && !e_raw.is_empty() {
                let ed = parse_date(e_raw, Some(sd));
                tasks[idx].duration = ((ed - sd).num_days() as i32 + 1).max(1);
            }
            let dur_span = if tasks[idx].milestone {
                0
            } else {
                tasks[idx].duration.max(1)
            };
            ends.insert(idx, s_off + dur_span);
        }

        let mut ordered = dated_leaves;
        ordered.sort_by_key(|&idx| (starts[&idx], ends[&idx], idx));
        let anchor_idx = ordered[0];
        let anchor_seq = tasks[anchor_idx].seq;

        for (order_pos, &cur_i) in ordered.iter().enumerate() {
            if order_pos == 0 || !tasks[cur_i].predecessors.trim().is_empty() {
                continue;
            }
            let s_cur = starts[&cur_i];
            let prior_candidates = &ordered[..order_pos];

            // 1) Exact FS+0 handoff
            if let Some(&chosen) = prior_candidates
                .iter()
                .filter(|&&c| ends[&c] == s_cur)
                .min_by_key(|&&c| cur_i.abs_diff(c))
            {
                tasks[cur_i].predecessors = format!("{}", tasks[chosen].seq);
                linked_count += 1;
                continue;
            }

            // 2) Short positive FS+lag (1..=30 days)
            if let Some(&chosen) = prior_candidates
                .iter()
                .filter(|&&c| {
                    let gap = s_cur - ends[&c];
                    (1..=30).contains(&gap)
                })
                .min_by_key(|&&c| (s_cur - ends[&c], cur_i.abs_diff(c)))
            {
                let lag = s_cur - ends[&chosen];
                tasks[cur_i].predecessors = format!("{}FS+{}", tasks[chosen].seq, lag);
                linked_count += 1;
                continue;
            }

            // 3) Overlapping SS+lag
            if let Some(&chosen) = prior_candidates
                .iter()
                .filter(|&&c| starts[&c] <= s_cur && s_cur < ends[&c])
                .min_by_key(|&&c| (cur_i.abs_diff(c), s_cur - starts[&c]))
            {
                let lag = s_cur - starts[&chosen];
                tasks[cur_i].predecessors = if lag > 0 {
                    format!("{}SS+{}", tasks[chosen].seq, lag)
                } else {
                    format!("{}SS", tasks[chosen].seq)
                };
                linked_count += 1;
                continue;
            }

            // 4) Fallback anchor
            tasks[cur_i].predecessors = if s_cur > 0 {
                format!("{}SS+{}", anchor_seq, s_cur)
            } else {
                format!("{}SS", anchor_seq)
            };
            linked_count += 1;
        }

        for (pos, &cur_i) in leaf_indices.iter().enumerate() {
            if starts.contains_key(&cur_i) || !tasks[cur_i].predecessors.trim().is_empty() {
                continue;
            }
            if pos > 0 {
                tasks[cur_i].predecessors = format!("{}", tasks[leaf_indices[pos - 1]].seq);
                linked_count += 1;
            } else if anchor_idx != cur_i {
                tasks[cur_i].predecessors = format!("{}", anchor_seq);
                linked_count += 1;
            }
        }
        return linked_count;
    }

    if existing_links > 0 {
        return 0;
    }

    static RE_CURE_PREV: OnceLock<Regex> = OnceLock::new();
    static RE_CURE_NEXT: OnceLock<Regex> = OnceLock::new();
    let re_prev = RE_CURE_PREV.get_or_init(|| Regex::new(r"(养护|水稳|底板浇筑|二衬)").unwrap());
    let re_next = RE_CURE_NEXT.get_or_init(|| Regex::new(r"(拆撑|沥青|灌浆|回填)").unwrap());

    for pos in 1..leaf_indices.len() {
        let cur_i = leaf_indices[pos];
        let prev_i = leaf_indices[pos - 1];
        let prev_seq = tasks[prev_i].seq;
        let prev_dur = tasks[prev_i].duration;
        let prev_name = tasks[prev_i].name.clone();
        let cur_name = tasks[cur_i].name.clone();

        let mut expr = format!("{}", prev_seq);
        for &(kw_a, kw_b, lag_hint) in PARALLEL_KEYWORDS {
            if prev_name.contains(kw_a) && cur_name.contains(kw_b) {
                if lag_hint < 0 || (kw_a == "二次衬砌" && kw_b == "灌浆") {
                    expr = format!("{}FS+{}", prev_seq, lag_hint.abs());
                } else {
                    let lag = lag_hint.min((prev_dur / 2).max(1));
                    expr = format!("{}SS+{}", prev_seq, lag);
                }
                break;
            }
        }
        if expr == format!("{}", prev_seq)
            && re_prev.is_match(&prev_name)
            && re_next.is_match(&cur_name)
        {
            expr = format!("{}FS+7", prev_seq);
        }
        tasks[cur_i].predecessors = expr;
        linked_count += 1;
    }

    linked_count
}
