//! Five parallel project scheduling domain profiles (`construction`, `software`, `integration`, `research`, `general`),
//! role inference, per-role person-day / person-month workload matrices, and domain resource metadata.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::cpm::{ComputedTask, IntensityMonthBucket};

pub const ALL_DOMAINS: &[&str] = &[
    "construction",
    "software",
    "integration",
    "research",
    "general",
];

pub fn normalize_domain(raw: &str) -> &'static str {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "" | "construction" | "civil" | "engineering" | "gantt" | "工程" | "工程施工" | "横道图" => {
            "construction"
        }
        "software" | "it" | "ai" | "rd" | "saas" | "dev" | "软件" | "软件研发" | "ai项目" => {
            "software"
        }
        "integration" | "gov" | "government" | "bid" | "bidding" | "tog" | "delivery" | "招投标" | "政企" | "集成" => {
            "integration"
        }
        "research" | "academic" | "grant" | "nsfc" | "lab" | "科研" | "课题" | "立项" => {
            "research"
        }
        "general" | "manufacturing" | "mes" | "aps" | "operations" | "ops" | "event" | "通用" | "制造" | "运营" => {
            "general"
        }
        _ => "construction",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DomainProfileMeta {
    pub id: &'static str,
    pub short_title: &'static str,
    pub full_title: &'static str,
    pub default_project_name: &'static str,
    pub default_workweek: i32,
    pub std_person_month_days: f64,
    pub task_noun: &'static str,
    pub qty_label: &'static str,
    pub role_label: &'static str,
    pub workers_label: &'static str,
    pub resource_section_title: &'static str,
    pub report_title: &'static str,
    pub owner_label: &'static str,
    pub supervision_label: &'static str,
    pub builder_label: &'static str,
    pub default_drawing_no: &'static str,
    pub default_author: &'static str,
    pub default_reviewer: &'static str,
    pub default_approver: &'static str,
}

pub fn get_domain_profile(domain: &str) -> DomainProfileMeta {
    match normalize_domain(domain) {
        "software" => DomainProfileMeta {
            id: "software",
            short_title: "软件/AI研发",
            full_title: "软件研发与 AI 智能体项目排期",
            default_project_name: "软件与 AI 研发项目总体排期计划",
            default_workweek: 5,
            std_person_month_days: 21.75,
            task_noun: "研发任务/模块",
            qty_label: "交付物/功能点",
            role_label: "负责岗位/角色",
            workers_label: "投入人数",
            resource_section_title: "算力·云环境与研发预算配置",
            report_title: "软件与AI研发项目进度计划、分角色人天投入及算力资源预算书",
            owner_label: "业务需求方/甲方",
            supervision_label: "PMO/质量评审组",
            builder_label: "研发承建团队",
            default_drawing_no: "PMO-PLAN-01",
            default_author: "研发PMO",
            default_reviewer: "技术架构师",
            default_approver: "研发总监",
        },
        "integration" => DomainProfileMeta {
            id: "integration",
            short_title: "政企招投标交付",
            full_title: "政企招投标与软硬件系统集成交付排期",
            default_project_name: "政企信息化集成交付总体实施计划",
            default_workweek: 6,
            std_person_month_days: 24.0,
            task_noun: "实施阶段/工作项",
            qty_label: "交付规模/套数",
            role_label: "项目组岗位",
            workers_label: "驻场/投入人数",
            resource_section_title: "软硬件到货批次与阶段资金计划",
            report_title: "项目实施总体进度计划、里程碑节点及项目组驻场人力与设备配置表",
            owner_label: "采购人/甲方单位",
            supervision_label: "第三方测评/验收机构",
            builder_label: "中标总集成商",
            default_drawing_no: "BID-PLAN-01",
            default_author: "解决方案架构师",
            default_reviewer: "交付质量总监",
            default_approver: "项目总负责人",
        },
        "research" => DomainProfileMeta {
            id: "research",
            short_title: "科研课题立项",
            full_title: "科研课题申报立项与实验攻关排期",
            default_project_name: "科研课题全周期攻关与成果排期计划",
            default_workweek: 5,
            std_person_month_days: 21.75,
            task_noun: "研究内容/子课题",
            qty_label: "考核指标/产出",
            role_label: "课题组成员角色",
            workers_label: "投入人数",
            resource_section_title: "科研经费科目与实验算力预算",
            report_title: "科研课题研究进度安排、阶段考核指标与研究人员人月及经费预算表",
            owner_label: "主管/资助部门",
            supervision_label: "学术委员会/依托单位",
            builder_label: "课题承担团队",
            default_drawing_no: "RES-PLAN-01",
            default_author: "核心科研骨干",
            default_reviewer: "依托单位科研处",
            default_approver: "课题负责人(PI)",
        },
        "general" => DomainProfileMeta {
            id: "general",
            short_title: "通用项目排期",
            full_title: "通用项目管理·制造排产与运营活动排期",
            default_project_name: "项目总体进度与团队资源排期计划",
            default_workweek: 6,
            std_person_month_days: 24.0,
            task_noun: "工作任务",
            qty_label: "目标产出量",
            role_label: "负责部门/岗位",
            workers_label: "投入人数",
            resource_section_title: "关键产线设备·物料与执行预算",
            report_title: "项目总体进度排期、分部门人力工时负荷与关键资源预算配置总表",
            owner_label: "发起方/客户",
            supervision_label: "统筹PMO/品控",
            builder_label: "项目执行团队",
            default_drawing_no: "OPS-PLAN-01",
            default_author: "项目统筹PMO",
            default_reviewer: "运营/生产主管",
            default_approver: "项目总负责人",
        },
        _ => DomainProfileMeta {
            id: "construction",
            short_title: "工程施工横道图",
            full_title: "工程施工进度横道图与国标双代号时标网络图",
            default_project_name: "新建工程施工总进度计划",
            default_workweek: 7,
            std_person_month_days: 28.0,
            task_noun: "施工工序",
            qty_label: "工程量",
            role_label: "主责工种/班组",
            workers_label: "单班人数",
            resource_section_title: "主要工程量强度与机械材料配置",
            report_title: "专项施工方案 第3章施工进度计划与第4章资源配置计划合册",
            owner_label: "建设单位",
            supervision_label: supervision_unit_label_const(),
            builder_label: "施工总承包单位",
            default_drawing_no: "施组-进度-01",
            default_author: "技术负责人",
            default_reviewer: "项目总工",
            default_approver: "项目经理",
        },
    }
}

const fn supervision_unit_label_const() -> &'static str {
    "监理单位"
}

/// Infer a clean domain-native role/team label when `task.role` is not explicitly set.
pub fn infer_task_role(domain: &str, explicit_role: &str, task_name: &str) -> String {
    let trimmed = explicit_role.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    let n = task_name;
    match normalize_domain(domain) {
        "software" => {
            if n.contains("需求") || n.contains("立项") || n.contains("PRD") || n.contains("规划") || n.contains("验收") {
                "产品/PM".to_string()
            } else if n.contains("UI") || n.contains("UX") || n.contains("原型") || n.contains("交互") || n.contains("视觉") {
                "UI/UX设计".to_string()
            } else if n.contains("前端") || n.contains("Web") || n.contains("界面") || n.contains("小程序") || n.contains("工作台") || n.contains("客户端") || n.contains("App") {
                "前端研发".to_string()
            } else if n.contains("模型") || n.contains("算法") || n.contains("RAG") || n.contains("智能体") || n.contains("Agent") || n.contains("微调") || n.contains("知识库") || n.contains("评测") {
                "AI算法".to_string()
            } else if n.contains("测试") || n.contains("QA") || n.contains("压测") || n.contains("联调") || n.contains("安全扫描") || n.contains("灰度") {
                "测试QA".to_string()
            } else if n.contains("部署") || n.contains("运维") || n.contains("容器") || n.contains("CI/CD") || n.contains("集群") || n.contains("上线") || n.contains("环境") {
                "DevOps运维".to_string()
            } else {
                "后端架构".to_string()
            }
        }
        "integration" => {
            if n.contains("调研") || n.contains("启动") || n.contains("蓝图") || n.contains("深化设计") || n.contains("架构") {
                "解决方案架构师".to_string()
            } else if n.contains("采购") || n.contains("硬件") || n.contains("服务器") || n.contains("网络") || n.contains("机房") || n.contains("到货") || n.contains("上架") {
                "硬件网络集成组".to_string()
            } else if n.contains("开发") || n.contains("接口") || n.contains("适配") || n.contains("迁移") || n.contains("中台") || n.contains("数据治理") {
                "定制研发与数据组".to_string()
            } else if n.contains("等保") || n.contains("测评") || n.contains("压测") || n.contains("联调") || n.contains("漏扫") {
                "测试与等保安全组".to_string()
            } else if n.contains("培训") || n.contains("试运行") || n.contains("运维") || n.contains("移交") {
                "培训与售后运维组".to_string()
            } else if n.contains("初验") || n.contains("终验") || n.contains("里程碑") {
                "项目管理PMO".to_string()
            } else {
                "现场驻场实施组".to_string()
            }
        }
        "research" => {
            if n.contains("开题") || n.contains("论证") || n.contains("总体") || n.contains("结题") || n.contains("答辩") {
                "课题负责人(PI)".to_string()
            } else if n.contains("理论") || n.contains("架构") || n.contains("机理") || n.contains("模型设计") || n.contains("专利") {
                "核心科研骨干".to_string()
            } else if n.contains("算法") || n.contains("攻关") || n.contains("仿真") || n.contains("论文") || n.contains("原型") {
                "博士生攻关组".to_string()
            } else if n.contains("数据") || n.contains("文献") || n.contains("采集") || n.contains("标注") || n.contains("对比实验") {
                "硕士生实验组".to_string()
            } else {
                "实验测试与科研助理".to_string()
            }
        }
        "general" => {
            if n.contains("立项") || n.contains("策划") || n.contains("筹备") || n.contains("方案") || n.contains("复盘") {
                "项目统筹PMO".to_string()
            } else if n.contains("设计") || n.contains("工艺") || n.contains("图纸") || n.contains("视觉") || n.contains("内容") {
                "设计/工艺组".to_string()
            } else if n.contains("采购") || n.contains("物料") || n.contains("供应链") || n.contains("外协") || n.contains("场地") {
                "采购供应链组".to_string()
            } else if n.contains("质检") || n.contains("品控") || n.contains("FAT") || n.contains("彩排") || n.contains("测试") {
                "品控/彩排验收组".to_string()
            } else if n.contains("宣发") || n.contains("投放") || n.contains("招商") || n.contains("物流") || n.contains("交付") {
                "市场宣发/交付组".to_string()
            } else {
                "生产制造/执行组".to_string()
            }
        }
        _ => {
            if n.contains("钻爆") || n.contains("洞挖") || n.contains("掘进") {
                "钻爆掘进班组".to_string()
            } else if n.contains("开挖") || n.contains("土方") || n.contains("清表") || n.contains("路基") {
                "土石方机械班组".to_string()
            } else if n.contains("初支") || n.contains("喷锚") || n.contains("管棚") || n.contains("支护") || n.contains("桩") || n.contains("帷幕") {
                "支护桩基班组".to_string()
            } else if n.contains("二衬") || n.contains("衬砌") || n.contains("混凝土") || n.contains("浇筑") || n.contains("仰拱") || n.contains("主体") || n.contains("底板") {
                "钢筋模板砼班组".to_string()
            } else if n.contains("钢构") || n.contains("钢柱") || n.contains("吊装") {
                "钢构吊装焊接组".to_string()
            } else if n.contains("防水") || n.contains("水稳") || n.contains("沥青") || n.contains("砌") || n.contains("装修") {
                "防水路面装饰组".to_string()
            } else {
                "测量试验及综合班".to_string()
            }
        }
    }
}

/// Domain-aware metadata for non-construction & construction resource categories.
pub fn domain_resource_meta(category: &str, fallback_unit: &str) -> Option<(String, String, f64, &'static str)> {
    match category {
        // Software / AI domain categories
        "gpu_hours" => Some((
            "GPU算力卡时消耗".to_string(),
            "卡时".to_string(),
            800.0,
            "8卡A100/H800训练推理节点池",
        )),
        "cloud_env" => Some((
            "云主机与测试集群资源".to_string(),
            "实例·天".to_string(),
            240.0,
            "K8s容器云开发联调与压测环境",
        )),
        "rd_budget" => Some((
            "研发与三方服务预算".to_string(),
            "万元".to_string(),
            35.0,
            "月度研发人力与API调用资金池",
        )),
        // Gov/Enterprise Integration & Bidding categories
        "hw_batch" => Some((
            "核心软硬件设备到货安装".to_string(),
            "台/套".to_string(),
            40.0,
            "服务器/网络安防/终端设备批次",
        )),
        "milestone_pay" => Some((
            "项目阶段资金拨付/投入".to_string(),
            "万元".to_string(),
            120.0,
            "合同首款/到货款/初验终验资金计划",
        )),
        "onsite_seat" => Some((
            "现场驻场实施与联调席位".to_string(),
            "人天".to_string(),
            180.0,
            "甲方现场驻场办公与联调测试席位",
        )),
        // Scientific Research & Grant categories
        "equip_fund" => Some((
            "科研仪器设备购置试制费".to_string(),
            "万元".to_string(),
            25.0,
            "专项科研设备与传感器采购计划",
        )),
        "compute_test_fund" => Some((
            "测试化验加工与算力材料费".to_string(),
            "万元".to_string(),
            15.0,
            "实验材料、表征测试与算力租用经费",
        )),
        "paper_patent" => Some((
            "论文专利与考核成果产出".to_string(),
            "项".to_string(),
            4.0,
            "高水平论文/发明专利/软著阶段指标",
        )),
        // General PM / Manufacturing / Operations categories
        "machine_hours" => Some((
            "核心产线/机台排产工时".to_string(),
            "台时".to_string(),
            480.0,
            "主力数控产线/总装工位排产产能",
        )),
        "material_kit" => Some((
            "关键物料与活动展陈套件".to_string(),
            "套".to_string(),
            120.0,
            "BOM齐套物料/活动主视觉物料批次",
        )),
        "op_budget" => Some((
            "项目执行与投放预算".to_string(),
            "万元".to_string(),
            50.0,
            "阶段采购/宣发投放/执行费用池",
        )),
        _ => {
            if !fallback_unit.is_empty() && matches!(fallback_unit, "万元" | "卡时" | "台时" | "人天" | "人月" | "台/套") {
                Some((
                    format!("专项资源消耗({})", fallback_unit),
                    fallback_unit.to_string(),
                    200.0,
                    "项目关键资源配置单元",
                ))
            } else {
                None
            }
        }
    }
}

/// Return true if a role string looks like a specific individual assignee name (e.g. "张三", "李四(后端)", "Alice")
/// rather than a multi-person department/group/trade.
pub fn looks_like_individual_person(role: &str) -> bool {
    let r = role.trim();
    if r.is_empty() || r.contains('/') {
        return false;
    }
    if r.starts_with('@') {
        return true;
    }
    let group_markers = [
        "组", "班", "部", "队", "团队", "岗", "架构", "研发", "开发", "测试", "QA", "运维",
        "DevOps", "设计", "产品", "PM", "PMO", "算法", "负责人", "PI", "骨干", "博士", "硕士",
        "助理", "经理", "总监", "工程师", "技工", "普工", "全栈", "前端", "后端", "客户端",
        "移动", "数据", "安全", "网络", "硬件", "集成", "实施", "交付", "商务", "采购", "制造",
        "装配", "调试", "财务", "法务", "运营", "市场", "策划", "场务", "木工", "钢筋", "混凝土",
        "测量", "机电", "安装", "土建", "装饰", "市政", "钻爆", "支护", "衬砌", "开挖", "课题",
        "成员", "专家", "顾问", "中心", "专员", "主管",
    ];
    let base = r.split(['(', '（', '·']).next().unwrap_or(r).trim();
    if base.is_empty() || group_markers.iter().any(|m| base.contains(m)) {
        return false;
    }
    let ch_cnt = base.chars().count();
    let all_cjk = base.chars().all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    (all_cjk && (2..=4).contains(&ch_cnt))
        || (base.chars().all(|c| c.is_ascii_alphabetic()) && (2..=16).contains(&ch_cnt))
}

/// 2027 China statutory holiday date intervals `(name, start_iso, end_iso)` + optional makeup working Saturdays/Sundays.
pub fn cn_2027_statutory_holidays(include_makeup_workdays: bool) -> (Vec<(&'static str, &'static str, &'static str)>, Vec<&'static str>) {
    let holidays = vec![
        ("元旦假期", "2027-01-01", "2027-01-03"),
        ("春节假期", "2027-02-05", "2027-02-13"),
        ("清明节假期", "2027-04-03", "2027-04-05"),
        ("劳动节假期", "2027-05-01", "2027-05-05"),
        ("端午节假期", "2027-06-09", "2027-06-11"),
        ("中秋节假期", "2027-09-15", "2027-09-17"),
        ("国庆节假期", "2027-10-01", "2027-10-07"),
    ];
    let makeups = if include_makeup_workdays {
        vec![
            "2027-01-31",
            "2027-02-14",
            "2027-04-25",
            "2027-05-08",
            "2027-09-26",
            "2027-10-09",
        ]
    } else {
        Vec::new()
    };
    (holidays, makeups)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RoleWorkloadRow {
    pub role: String,
    pub task_count: usize,
    pub person_days: i32,
    #[serde(default)]
    pub fte_person_days: f64,
    pub person_months: f64,
    pub peak_concurrent: i32,
    #[serde(default)]
    pub peak_concurrent_fte: f64,
    pub monthly_peaks: Vec<i32>,
    pub monthly_person_days: Vec<i32>,
    #[serde(default)]
    pub monthly_peak_ftes: Vec<f64>,
    #[serde(default)]
    pub monthly_fte_days: Vec<f64>,
    #[serde(default)]
    pub redline_cap: i32,
    #[serde(default)]
    pub redline_cap_fte: f64,
    #[serde(default)]
    pub over_cap_days: usize,
    #[serde(default)]
    pub is_person_conflict: bool,
    pub sample_tasks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct RoleWorkloadSummary {
    pub total_person_days: i32,
    #[serde(default)]
    pub total_fte_person_days: f64,
    pub total_person_months: f64,
    pub std_person_month_days: f64,
    pub roles: Vec<RoleWorkloadRow>,
}

pub fn compute_role_workloads(
    domain: &str,
    tasks: &[ComputedTask],
    total_work_days: i32,
    months: &[IntensityMonthBucket],
    capacity_redlines: &BTreeMap<String, f64>,
) -> RoleWorkloadSummary {
    let prof = get_domain_profile(domain);
    let horizon = total_work_days.max(1) as usize;
    let mut role_order: Vec<String> = Vec::new();
    let mut daily_map: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut pday_map: BTreeMap<String, f64> = BTreeMap::new();
    let mut cnt_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut sample_map: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for t in tasks {
        if t.is_summary || t.milestone || t.duration <= 0 {
            continue;
        }
        let fte = t.effective_registered_fte();
        if fte <= 1e-6 {
            continue;
        }
        let r = if t.role.trim().is_empty() {
            infer_task_role(domain, "", &t.name)
        } else {
            t.role.clone()
        };
        if !daily_map.contains_key(&r) {
            role_order.push(r.clone());
            daily_map.insert(r.clone(), vec![0.0_f64; horizon]);
        }
        let s = (t.es.max(0) as usize).min(horizon);
        let e = (t.ef.max(0) as usize).min(horizon).max(s);
        let active_d = (e - s) as f64;
        *pday_map.entry(r.clone()).or_insert(0.0) += active_d * fte;
        *cnt_map.entry(r.clone()).or_insert(0) += 1;
        if let Some(arr) = daily_map.get_mut(&r) {
            for slot in &mut arr[s..e] {
                *slot += fte;
            }
        }
        let samples = sample_map.entry(r).or_default();
        if samples.len() < 3 && !samples.contains(&t.name) {
            samples.push(t.name.clone());
        }
    }

    let r2 = |v: f64| (v * 100.0).round() / 100.0;
    let mut total_fte_pd = 0.0_f64;
    let mut rows = Vec::with_capacity(role_order.len());
    for r in role_order {
        let arr = &daily_map[&r];
        let fte_pd = r2(*pday_map.get(&r).unwrap_or(&0.0));
        total_fte_pd += fte_pd;
        let peak_fte = r2(arr.iter().copied().fold(0.0_f64, f64::max));
        let peak_int = peak_fte.ceil() as i32;
        let mut m_peaks = Vec::with_capacity(months.len());
        let mut m_pdays = Vec::with_capacity(months.len());
        let mut m_peak_ftes = Vec::with_capacity(months.len());
        let mut m_fte_days = Vec::with_capacity(months.len());
        for mb in months {
            let ms = (mb.start_offset.max(0) as usize).min(horizon);
            let me = (mb.end_offset.max(0) as usize).min(horizon).max(ms);
            let sl = &arr[ms..me];
            let mpk_f = r2(sl.iter().copied().fold(0.0_f64, f64::max));
            let mpd_f = r2(sl.iter().copied().sum::<f64>());
            m_peak_ftes.push(mpk_f);
            m_fte_days.push(mpd_f);
            m_peaks.push(mpk_f.ceil() as i32);
            m_pdays.push(mpd_f.round() as i32);
        }
        let cap_key = format!("role:{}", r);
        let explicit_cap = capacity_redlines.get(&cap_key).copied().unwrap_or(0.0);
        let is_indiv = looks_like_individual_person(&r);
        let eff_cap_fte = if explicit_cap > 0.0 {
            explicit_cap
        } else if is_indiv {
            1.0
        } else {
            0.0
        };
        let over_cap_days = if eff_cap_fte > 0.0 {
            arr.iter().filter(|&&v| v > eff_cap_fte + 1e-6).count()
        } else {
            0
        };
        let is_person_conflict = (is_indiv || (eff_cap_fte > 0.0 && eff_cap_fte <= 1.0 + 1e-6))
            && peak_fte > 1.0 + 1e-6;
        let pm = ((fte_pd / prof.std_person_month_days) * 10.0).round() / 10.0;
        rows.push(RoleWorkloadRow {
            role: r.clone(),
            task_count: *cnt_map.get(&r).unwrap_or(&0),
            person_days: fte_pd.round() as i32,
            fte_person_days: fte_pd,
            person_months: pm,
            peak_concurrent: peak_int,
            peak_concurrent_fte: peak_fte,
            monthly_peaks: m_peaks,
            monthly_person_days: m_pdays,
            monthly_peak_ftes: m_peak_ftes,
            monthly_fte_days: m_fte_days,
            redline_cap: explicit_cap.ceil() as i32,
            redline_cap_fte: eff_cap_fte,
            over_cap_days,
            is_person_conflict,
            sample_tasks: sample_map.remove(&r).unwrap_or_default(),
        });
    }

    total_fte_pd = r2(total_fte_pd);
    let total_pm = ((total_fte_pd / prof.std_person_month_days) * 10.0).round() / 10.0;
    RoleWorkloadSummary {
        total_person_days: total_fte_pd.round() as i32,
        total_fte_person_days: total_fte_pd,
        total_person_months: total_pm,
        std_person_month_days: prof.std_person_month_days,
        roles: rows,
    }
}
