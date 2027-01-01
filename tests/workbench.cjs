// Run with Node and Playwright installed. Set CHROMIUM for a system browser.
const {chromium} = require('playwright');
const assert = require('node:assert/strict');
const {pathToFileURL} = require('node:url');
const path = require('node:path');

(async () => {
  const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
  try {
    const p = await browser.newPage({viewport:{width:1500,height:900}});
    const errors = [];
    p.on('pageerror', err => { console.error('PAGEERROR:', err); errors.push(String(err)); });
    p.on('console', msg => { if (msg.type() === 'error') { console.error('CONSOLE_ERROR:', msg.text()); errors.push(msg.text()); } });
    p.setDefaultTimeout(4500);
    await p.goto(pathToFileURL(path.resolve(__dirname,'../web/open-zebra.html')).href);

    const FORBIDDEN_CONST_LEAK_RE = /AutoCAD|\.dxf|双代号|时标网络图|混凝土|拌合站|施工|施组|工程量清单|BoQ|前锋线|斑马进度|\.mpp|\.xer/i;

    // =========================================================================
    // PART 1: PORTAL HOME HUB & FIVE DISTINCT DOMAIN WORKSPACES E2E VERIFICATION
    // =========================================================================
    // 0) Default landing MUST render Portal Home Hub with 5 independent product cards & smart dropzone
    assert.equal(await p.evaluate(() => document.documentElement.dataset.workspace), 'portal');
    assert.ok(await p.isVisible('#portalHub'));
    assert.equal(await p.locator('#portalHub article.portal-card').count(), 5);
    for (const wsKey of ['software', 'gov', 'research', 'manufacturing', 'construction']) {
      assert.ok(await p.isVisible(`article.portal-card[data-ws-card="${wsKey}"]`));
    }
    assert.ok(await p.isVisible('#portalSmartDrop'));
    assert.ok(!(await p.isVisible('#plan')));

    // 1) Module 1: 💻 Software & AI R&D Workspace (Linear/Vercel Geek Swimlane + PERT + Mermaid Split)
    await p.click('[data-enter-ws="software"]');
    assert.equal(await p.evaluate(() => document.documentElement.dataset.workspace), 'software');
    assert.ok(await p.isVisible('#wsSoftware'));
    assert.ok(!(await p.isVisible('#portalHub')));
    assert.ok(!(await p.isVisible('#plan')));
    assert.doesNotMatch(await p.evaluate(() => document.body.innerText), FORBIDDEN_CONST_LEAK_RE);
    assert.ok(await p.locator('#swSwimlaneGrid .sw-lane-row').count() >= 5);
    assert.ok(await p.locator('#swSwimlaneGrid .sw-task-block.is-conflict').count() >= 2, 'should highlight overlapping 200% collision tasks');
    assert.match(await p.textContent('#swClashHeadline'), /李四.*200%.*撞车/);
    assert.match(await p.textContent('#swPertDates'), /P50 .* ｜ P85 /);

    // Edit assignee to named person + 0.5 FTE + 4 person-days effort -> auto-computes 8d duration
    await p.fill('#swInspRole', '张三 · 后端');
    await p.dispatchEvent('#swInspRole', 'change');
    await p.fill('#swInspFte', '0.5');
    await p.dispatchEvent('#swInspFte', 'change');
    await p.fill('#swInspEffort', '4');
    await p.dispatchEvent('#swInspEffort', 'change');
    assert.equal(await p.inputValue('#swInspDur'), '8');

    // Test 2027 China statutory holidays 1-click preset in modern workspace modal
    await p.click('#wsHolidayBtn');
    assert.ok(await p.isVisible('#wsHolidayDialog[open]'));
    await p.click('#wsBtn2027Shift');
    assert.match(await p.inputValue('#wsHolBreaks'), /2027-10-01~2027-10-07[\s\S]*\+2027-10-09/);
    await p.click('#wsBtnHolClear');
    await p.click('#wsBtnHolApply');

    // Trigger Hard-Cap Auto-Queueing (`锁死人数硬上限自动排队算真实发版日`) -> 0 collisions + Undo
    const swCycleBefore = await p.textContent('#swCycleSpan');
    await p.click('#swBtnHardQueue');
    assert.equal(await p.locator('#swSwimlaneGrid .sw-task-block.is-conflict').count(), 0);
    assert.equal(await p.textContent('#swClashPill'), '✓ 0 撞车');
    assert.ok(await p.isVisible('#swExplainLog'));
    const swCycleAfter = await p.textContent('#swCycleSpan');
    assert.notEqual(swCycleAfter, swCycleBefore);
    await p.click('#wsUndoBtn');
    assert.equal(await p.textContent('#swCycleSpan'), swCycleBefore);
    await p.click('#wsRedoBtn');
    assert.equal(await p.textContent('#swCycleSpan'), swCycleAfter);

    // Switch Software View B (Sprint x PERT) & View C (Mermaid Bidirectional Split) + Software Export
    await p.click('#swViewTabs [data-sw-view="pert"]');
    assert.ok(await p.isVisible('#swPanelPert'));
    assert.ok(await p.locator('#swSprintWaterlines .sw-sprint-box').count() >= 2);
    assert.ok(await p.locator('#swPertTbody tr').count() >= 8);
    await p.click('#swViewTabs [data-sw-view="mermaid"]');
    assert.ok(await p.isVisible('#swPanelMermaid'));
    assert.match(await p.inputValue('#swMermaidInput'), /^gantt\s+title /);
    assert.ok(await p.locator('#swMermaidPreviewBox svg').count() === 1);
    assert.doesNotMatch(await p.evaluate(() => document.body.innerText), FORBIDDEN_CONST_LEAK_RE);
    const swMmdDl = p.waitForEvent('download', { timeout: 10000 });
    await p.click('#swExpMermaid');
    assert.match(require('node:fs').readFileSync(await (await swMmdDl).path(), 'utf8'), /open-zebra-domain: software/);

    // Return to Portal Home Hub -> enter Module 2: 🏛️ Gov & Enterprise Bidding Workspace
    await p.click('#btnBackPortal');
    assert.equal(await p.evaluate(() => document.documentElement.dataset.workspace), 'portal');
    assert.ok(await p.isVisible('#portalHub'));

    await p.click('[data-enter-ws="gov"]');
    assert.equal(await p.evaluate(() => document.documentElement.dataset.workspace), 'gov');
    assert.ok(await p.isVisible('#wsGov'));
    assert.doesNotMatch(await p.evaluate(() => document.body.innerText), FORBIDDEN_CONST_LEAK_RE);
    assert.match(await p.textContent('#govBidLimitVerdict'), /满足废标红线/);
    assert.ok(await p.locator('#govMilestoneGates .gov-gate-node').count() >= 4);
    assert.ok(await p.isVisible('#govComplianceCard'));

    // Edit task with 0.5 FTE, then toggle Blind-Bid 1-Click Anonymization (`暗标一键脱敏模式`)
    await p.locator('#govStageTbody .gov-in-fte').first().fill('0.5');
    await p.locator('#govStageTbody .gov-in-fte').first().dispatchEvent('change');
    await p.click('#govBlindBidToggle');
    assert.equal(await p.getAttribute('#govBlindBidToggle', 'aria-pressed'), 'true');
    assert.ok(await p.isVisible('#govBlindShield'));
    assert.match(await p.textContent('#govSealStamp'), /合规审讫/);
    const govVisTxt = await p.evaluate(() => document.body.innerText);
    assert.ok(!govVisTxt.includes('华信数智'), 'company name must be scrubbed in blind-bid mode');
    assert.ok(!govVisTxt.includes('张建国'), 'personal name must be scrubbed in blind-bid mode');
    assert.doesNotMatch(govVisTxt, FORBIDDEN_CONST_LEAK_RE);
    const govSvgDl = p.waitForEvent('download', { timeout: 10000 });
    await p.click('#govExpCleanSvg');
    const govSvgTxt = require('node:fs').readFileSync(await (await govSvgDl).path(), 'utf8');
    assert.ok(govSvgTxt.includes('<svg') && !govSvgTxt.includes('华信数智') && !govSvgTxt.includes('张建国'));

    // Return to Portal -> enter Module 3: 🎓 Scientific Research & NSFC Grant Workspace
    await p.click('#btnBackPortal');
    await p.click('[data-enter-ws="research"]');
    assert.equal(await p.evaluate(() => document.documentElement.dataset.workspace), 'research');
    assert.ok(await p.isVisible('#wsResearch'));
    assert.doesNotMatch(await p.evaluate(() => document.body.innerText), FORBIDDEN_CONST_LEAK_RE);
    assert.ok(await p.locator('#resAnnualVolumes .res-year-vol').count() >= 2);
    assert.ok(await p.locator('#resVectorFigureBox svg').count() === 1);
    assert.match(await p.textContent('#resFormalLamp'), /12 人月\/年超限警报/);
    assert.ok(await p.locator('#resPmTbody .res-pm-over').count() >= 1);

    // Add research task with 0.5 FTE, then click 1-Click Comply <=12 person-months/yr (`一键合规匀平至 ≤12 人月/年`)
    await p.click('#resBtnAddTask');
    await p.click('#resBtnAutoComply12m');
    assert.equal(await p.locator('#resPmTbody .res-pm-over').count(), 0);
    assert.match(await p.textContent('#resFormalLamp'), /形审绿灯/);
    const resSvgDl = p.waitForEvent('download', { timeout: 10000 });
    await p.click('#resExpFigureSvg');
    assert.match(require('node:fs').readFileSync(await (await resSvgDl).path(), 'utf8'), /第 1 年度/);

    // Return to Portal -> enter Module 4: 🏭 Manufacturing APS & Operations Workspace
    await p.click('#btnBackPortal');
    await p.click('[data-enter-ws="manufacturing"]');
    assert.equal(await p.evaluate(() => document.documentElement.dataset.workspace), 'manufacturing');
    assert.ok(await p.isVisible('#wsManufacturing'));
    assert.doesNotMatch(await p.evaluate(() => document.body.innerText), FORBIDDEN_CONST_LEAK_RE);
    assert.ok(await p.locator('#mfgDispatchBoard .mfg-wc-row').count() >= 4);
    assert.ok(await p.locator('#mfgLoadHistogram .mfg-hbar.is-over').count() >= 1, 'initial CNC bottleneck should show >100% red overload bars');

    // Edit work order with 0.5 machine FTE, insert Rush Order, then run Finite-Capacity Auto-Leveling (`有限产能自动排产削峰`)
    await p.click('#mfgBtnInsertRush');
    await p.click('#mfgBtnFiniteCap');
    assert.equal(await p.locator('#mfgLoadHistogram .mfg-hbar.is-over').count(), 0);
    assert.ok(await p.isVisible('#mfgExplainBox'));
    assert.match(await p.textContent('#mfgExplainBox'), /有限产能自动排产调单白盒清单/);
    const mfgCsvDl = p.waitForEvent('download', { timeout: 10000 });
    await p.click('#mfgExpDispatchCsv');
    assert.match(require('node:fs').readFileSync(await (await mfgCsvDl).path(), 'utf8'), /工作中心\/产线,生产工单名称/);

    // Test Portal Smart File Drop/Upload Auto-Detection (.mmd -> jumps automatically to #software!)
    await p.click('#btnBackPortal');
    assert.equal(await p.evaluate(() => document.documentElement.dataset.workspace), 'portal');
    await p.setInputFiles('#portalFileInput', {
      name: 'agent_sprint.mmd',
      mimeType: 'text/plain',
      buffer: Buffer.from('gantt\n    title AI智能体冲刺\n    dateFormat YYYY-MM-DD\n    section 研发\n    RAG检索API开发 :t1, 2027-03-01, 6d\n    前端对话联调 :t2, after t1, 5d', 'utf8')
    });
    await p.waitForFunction(() => document.documentElement.dataset.workspace === 'software');
    assert.ok(await p.isVisible('#wsSoftware'));

    // =========================================================================
    // PART 2: MODULE 5 (🏗️ CONSTRUCTION BLUEPRINT & JGJ/T 121 DUAL-CODE NETWORK)
    // =========================================================================
    await p.click('#btnBackPortal');
    await p.click('[data-enter-ws="construction"]');
    assert.equal(await p.evaluate(() => document.documentElement.dataset.workspace), 'construction');
    assert.ok(await p.isVisible('#plan'));

    const load = async tasks => {
      await p.setInputFiles('#fileImportInput', {
        name:'test.json',mimeType:'application/json',
        buffer:Buffer.from(JSON.stringify({meta:{project_name:'施工进度计划',start_date:'2027-03-01'},tasks}))
      });
      // File.text() finishes asynchronously after the change event.
      await p.waitForFunction(n => document.querySelectorAll('#gridTbody tr').length === n, tasks.length);
    };
    await p.click('[data-view=network]');
    const labels=await p.locator('#svgViewport .svg-task-hit').evaluateAll(groups=>
      groups.map(g=>Array.from(g.querySelectorAll('text'),el=>el.textContent).join('')));
    for (const name of ['洞口边仰坡截水沟及分层刷坡喷锚','超前大管棚导向墙与管棚注浆施作','拱顶回填灌浆与地质雷达无损检测'])
      assert.ok(labels.some(label=>label.includes(name)));
    await p.click('[data-view=combo]');
    await p.locator('.fold').first().click();
    assert.ok(await p.locator('#gridTbody tr[hidden]').count() > 0);
    await p.locator('.fold').first().click();
    assert.equal(await p.locator('#gridTbody tr[hidden]').count(),0);
    await p.setViewportSize({width:375,height:812});
    assert.ok(await p.locator('.table-wrapper').evaluate(el=>el.scrollWidth<=el.clientWidth));
    await p.setViewportSize({width:1500,height:900});
    const tasks = [2,10,3].map((duration,i)=>({duration,name:['开挖','基础','回填'][i],predecessors:i?String(i):''}));
    await load(tasks);
    const days = () => p.textContent('#kpiTotalDays');
    assert.equal(await days(),'15 日历天');
    assert.equal(await p.innerText('#projectName'),'施工进度计划');
    assert.equal(await p.locator('#gridTbody .bar:visible').count(),3);
    await p.click('#showAll');
    assert.ok(await p.locator('[data-col=workers]').first().isVisible());
    assert.equal(await p.locator('#gridTbody .bar:visible').count(),0);
    await p.click('#showTimeline');
    await p.locator('#gridTbody .bar').first().click();
    assert.ok(await p.isVisible('#spotlightBanner'));
    await p.click('#btnClearSpotlight');
    await p.click('#expandGrid');
    await p.keyboard.press('Escape');
    assert.equal(await p.getAttribute('#expandGrid','aria-pressed'),'false');
    await p.locator('.b-ins').first().click();
    assert.equal(await days(),'15 日历天');
    assert.equal(await p.locator('[data-col=pred]').last().inputValue(),'3');
    await p.click('#undo');
    assert.equal(await p.locator('.b-del').count(),3);
    await p.click('#redo');
    await p.reload();
    await p.locator('.b-del').nth(1).click();
    assert.equal(await days(),'15 日历天');
    await p.click('[data-view=gantt]');
    await p.locator('.in-dur').first().evaluate(el=>{
      const data=new DataTransfer();
      data.setData('text/plain','3\n11');
      el.dispatchEvent(new ClipboardEvent('paste',{clipboardData:data,bubbles:true}));
    });
    assert.equal(await days(),'17 日历天');
    await p.click('#undo');
    async function drag(row,mode,dx,dy=0) {
      const bar=p.locator('[data-row="'+row+'"][data-mode="'+mode+'"]');
      await bar.scrollIntoViewIfNeeded();
      const b=await bar.boundingBox();
      const x=b.x+b.width/2,y=b.y+b.height/2;
      await p.mouse.move(x,y);
      await p.mouse.down();
      await p.mouse.move(x+dx,y+dy,{steps:5});
      await p.mouse.up();
    }
    await drag(0,'right',44);
    assert.equal(await days(),'17 日历天');
    await drag(0,'move',44);
    assert.equal(await days(),'19 日历天');
    await drag(0,'left',22);
    assert.equal(await days(),'19 日历天');
    assert.equal(await p.locator('.in-dur').first().inputValue(),'3');
    await p.click('#linkMode');
    await drag(0,'move',100,48);
    assert.equal(await p.locator('[data-col=pred]').last().inputValue(),'2,1FS');
    await drag(2,'move',-100,-48);
    assert.equal(await days(),'19 日历天');
    await load(Array.from({length:65},(_,i)=>({name:'工序'+(i+1),duration:2,predecessors:i?String(i):''})));
    await p.click('#btnPrintPdf');
    await p.fill('#checker','张工');
    if (process.env.SCREEN) {
      await p.screenshot({path:'/tmp/oz-wide.png'});
      await p.setViewportSize({width:390,height:800});
      await p.screenshot({path:'/tmp/oz-small.png'});
      await p.setViewportSize({width:1500,height:900});
    }
    assert.ok(await p.locator('#preview .sheet').count()>1);
    await p.click('#saveSheet');
    const pdf=await p.pdf({preferCSSPageSize:true,path:process.env.PRINT_FILE});
    assert.ok(pdf.length>10000);
    await load([{name:'土方',duration:2,workers_per_shift:8}]);
    await p.click('#controlOpen');
    await p.click('#baseSave');
    await p.selectOption('#week','5');
    await p.fill('#breaks','2027-03-03~2027-03-04\n+2027-03-06');
    await p.fill('#capacity','6');
    await p.fill('#volume','12000');
    await p.fill('#units','3');
    await p.fill('#rate','500');
    await p.fill('#eff','80');
    await p.check('#estimate');
    await p.fill('#realStart','2027-03-01');
    await p.fill('#realEnd','2027-03-13');
    await p.click('#ctrlApply');
    assert.equal(await days(),'15 日历天');
    assert.equal(await p.locator('.in-dur').first().inputValue(),'10');
    assert.equal(await p.locator('#svgViewport [data-track]').count(),2);
    await p.reload();
    await p.click('#controlOpen');
    assert.match(await p.textContent('#resourceSummary'),/80 人班.*超限 10 天/);
    assert.match(await p.textContent('#comparison'),/滞后11天/);
    if (process.env.SCREEN) {
      await p.screenshot({path:'/tmp/control.png'});
      await p.setViewportSize({width:390,height:800});
      await p.screenshot({path:'/tmp/mobile.png'});
    }
    await p.selectOption('#taskWeek','natural');
    await p.click('#ctrlApply');
    assert.equal(await days(),'10 日历天');
    await load(tasks);
    async function moveBar(i,delta,edge=false) {
      const bar=p.locator('#gridTbody .bar').nth(i);
      await bar.scrollIntoViewIfNeeded();
      const box=await bar.boundingBox();
      const unit=await bar.evaluate(b=>b.parentElement.clientWidth/b.dataset.days);
      const x=box.x+(edge?box.width-2:box.width/2), y=box.y+6;
      await p.mouse.move(x,y);
      await p.mouse.down();
      await p.mouse.move(x+unit*delta,y);
      assert.ok(await p.isVisible('#dragTip'));
      await p.mouse.up();
    }
    const firstBar=p.locator('#gridTbody .bar').first();
    await firstBar.scrollIntoViewIfNeeded();
    const {x,y}=await firstBar.boundingBox();
    for (const dx of [4,3]) {
      await p.mouse.move(x+5,y+6);
      await p.mouse.down();
      await p.mouse.move(x+5+dx,y+6);
      assert.equal(await p.isVisible('#dragTip'),dx===4);
      await p.mouse.up();
      assert.equal(await p.isVisible('#spotlightBanner'),dx===3);
    }
    await p.click('#btnClearSpotlight');
    await moveBar(0,2,true);
    assert.equal(await days(),'17 日历天');
    await moveBar(1,3);
    assert.equal(await p.locator('[data-col=pred]').nth(1).inputValue(),'1FS+3');
    await p.click('#undo');
    assert.equal(await days(),'17 日历天');
    await p.click('#redo');
    assert.equal(await days(),'20 日历天');
    await moveBar(0,1);
    assert.equal(await days(),'21 日历天');
    await p.click('#projectOpen');
    await p.fill('#inLimitDays','24');
    assert.match(await p.textContent('#contractBadge'),/提前 3 天/);
    await p.fill('#contractEnd','2027-03-14');
    assert.equal(await p.inputValue('#inLimitDays'),'14');
    assert.match(await p.textContent('#contractBadge'),/超合同节点 7 天/);
    await p.click('#compress');
    assert.equal(await days(),'14 日历天');
    await p.click('#undo');
    assert.equal(await days(),'21 日历天');
    await p.click('#redo');
    await p.reload();
    assert.equal(await days(),'14 日历天');
    await p.click('#projectOpen');
    await p.fill('#inLimitDays','1');
    await p.click('#compress');
    assert.equal(await days(),'14 日历天');
    await p.click('[data-view=network]');
    assert.match(await p.textContent('#svgViewport .svg-task-hit title'),/总时差.*自由时差/);
    await p.click('[data-view=labor]');
    assert.doesNotMatch(await p.textContent('#svgViewport'),/虚工作|波形线|关键工作/);
    await p.click('#fitWidth');
    assert.ok(await p.locator('#svgViewport').evaluate(v=>v.scrollWidth<=v.clientWidth+1));
    await p.click('[data-view=combo]');
    for(const id of ['projectOpen','controlOpen','frontlineOpen','periodOpen','intensityOpen','auditOpen','btnPrintPdf','btnOpenAiTpl','btnPasteExcel','btnExportPlanMd']){
      await p.evaluate(id=>document.getElementById(id).click(),id);
      assert.ok(await p.isVisible('dialog[open]'));
      await p.keyboard.press('Escape');
      assert.equal(await p.locator('dialog[open]').count(),0);
    }
    for(const type of ['Dxf','Svg','Png','Xer','MspXml','PlanMd']){
      if(type==='PlanMd') await p.evaluate(()=>document.getElementById('btnExportPlanMd').click());
      const pending=p.waitForEvent('download',{timeout:10000});
      await p.evaluate(type=>document.getElementById(type==='PlanMd'?'btnDownloadPlanMd':'btnExport'+type).click(),type);
      const bytes=require('node:fs').readFileSync(await (await pending).path());
      assert.match(bytes.toString('utf8',0,4096),{Dxf:/SECTION/,Svg:/<svg/,Png:/PNG/,Xer:/^ERMHDR\t22\.12/,MspXml:/<Project/,PlanMd:/3\.1-1/}[type]);
    }
    // Verify Primavera P6 (.xer) drag/upload with raw GB18030 Chinese bytes + 0x80 Euro byte in CURRTYPE
    const gbLines = [
      'ERMHDR\t22.12\t2026-09-01\tProject\tADMIN',
      '%T\tCURRTYPE',
      '%F\tcurr_id\tcurr_symbol',
      '%R\t15\t__EURO__\t',
      '%T\tCALENDAR',
      '%F\tclndr_id\tdefault_flag\tclndr_name\tday_hr_cnt\tweek_hr_cnt',
      '%R\t6590\tY\t7天工作制\t8\t40',
      '%T\tPROJECT',
      '%F\tproj_id\tproject_flag\tproj_short_name\tclndr_id',
      '%R\t1\tY\tP6DEMO\t6590',
      '%T\tPROJWBS',
      '%F\twbs_id\tproj_id\tparent_wbs_id\tproj_node_flag\tseq_num\twbs_name',
      '%R\t10\t1\t\tY\t1\tP6总控进度测试',
      '%R\t20\t1\t10\tN\t1\t场坪与环保工程',
      '%T\tTASK',
      '%F\ttask_id\tproj_id\twbs_id\tclndr_id\ttask_type\tstatus_code\ttask_code\ttask_name\ttarget_drtn_hr_cnt\ttarget_start_date\ttarget_end_date',
      '%R\t101\t1\t20\t6590\tTT_Task\tTK_NotStart\tA7455\t洞口喷播及场坪（含污水处理系统）\t488\t2026-10-01 08:00\t2026-11-30 16:00',
      '%R\t102\t1\t20\t6590\tTT_Task\tTK_NotStart\tA7460\t污水处理设备联调\t240\t2026-11-21 08:00\t2026-12-20 16:00',
      '%T\tTASKPRED',
      '%F\ttask_pred_id\ttask_id\tpred_task_id\tpred_type\tlag_hr_cnt',
      '%R\t1\t102\t101\tPR_FS\t-80',
      '%E'
    ].join('\r\n');
    // Encode Chinese test payload to real GB18030 via python3 one-liner or iconv-free mapping
    const xerGbBuf = require('node:child_process').execFileSync('python3', [
      '-c',
      'import sys; b = sys.stdin.read().encode("gb18030").replace(b"__EURO__", b"\\x80"); sys.stdout.buffer.write(b)'
    ], { input: gbLines });
    await p.setInputFiles('#fileImportInput', { name: 'p6_gb18030.xer', mimeType: 'application/octet-stream', buffer: xerGbBuf });
    await p.waitForFunction(() => document.querySelector('#projectName')?.textContent === 'P6总控进度测试');
    assert.equal(await days(), '81 日历天');
    assert.equal(await p.locator('#gridTbody tr').count(), 3);
    assert.equal(await p.locator('[data-col=name]').nth(1).inputValue(), '洞口喷播及场坪（含污水处理系统）');
    assert.equal(await p.locator('.in-dur').nth(1).inputValue(), '61');
    assert.equal(await p.locator('[data-col=pred]').nth(2).inputValue(), '2FS-10');
    // Export Primavera P6 (.xer) from workbench and re-import it to verify 100% browser round-trip
    const xerDl = p.waitForEvent('download', { timeout: 10000 });
    await p.evaluate(() => document.getElementById('btnExportXer').click());
    const exportedXerBuf = require('node:fs').readFileSync(await (await xerDl).path());
    assert.match(exportedXerBuf.toString('utf8'), /ERMHDR\t22\.12[\s\S]*%T\tPROJWBS[\s\S]*%T\tTASK[\s\S]*A7455[\s\S]*%T\tTASKPRED/);
    await load([{ name: '临时清空', duration: 1 }]);
    assert.equal(await days(), '1 日历天');
    await p.setInputFiles('#fileImportInput', { name: 'roundtrip_out.xer', mimeType: 'application/octet-stream', buffer: exportedXerBuf });
    await p.waitForFunction(() => document.querySelector('#projectName')?.textContent === 'P6总控进度测试');
    assert.equal(await days(), '81 日历天');
    assert.equal(await p.locator('.in-dur').nth(1).inputValue(), '61');
    assert.equal(await p.locator('[data-col=pred]').nth(2).inputValue(), '2FS-10');

    // === Verify v2.5.0 Five Zebra Flagship Features (A, B, C, D, E) ===
    if (await p.locator('dialog[open]').count()) await p.keyboard.press('Escape');
    // Feature B: WBS Partition Swimlanes & Parent-Child Folded Network on Multi-Section Tunnel Template
    await p.click('#btnOpenAiTpl');
    await p.selectOption('#tplType', 'tunnel');
    await p.click('#btnConfirmTpl');
    await p.waitForFunction(() => document.querySelectorAll('#gridTbody tr').length >= 15);
    await p.click('[data-view=network]');
    assert.equal(await p.locator('#svgViewport .net-zone-tag').count(), 4);
    const fullNetHits = await p.locator('#svgViewport .svg-task-hit').count();
    assert.ok(fullNetHits >= 12);
    await p.click('#btnFoldAllZones');
    assert.equal(await p.locator('#svgViewport .svg-task-hit').count(), 4);
    await p.click('#btnFoldAllZones');
    assert.equal(await p.locator('#svgViewport .svg-task-hit').count(), fullNetHits);
    await p.click('#toggleZones');
    assert.equal(await p.locator('#svgViewport .net-zone-tag').count(), 0);
    await p.click('#toggleZones');
    assert.equal(await p.locator('#svgViewport .net-zone-tag').count(), 4);
    await p.click('[data-view=combo]');

    // Feature A: Dual-Code Network Frontline & 1-Click Straighten Frontline (+ Ctrl+Z Undo)
    await load([
      { name: '路基清表', duration: 10, progress_pct: 40, workers_per_shift: 12 },
      { name: '管网开挖', duration: 10, predecessors: '1', workers_per_shift: 16 }
    ]);
    assert.equal(await days(), '20 日历天');
    await p.click('#frontlineOpen');
    await p.fill('#flStatusDate', '2027-03-08');
    await p.dispatchEvent('#flStatusDate', 'change');
    assert.equal(await p.locator('#svgViewport .net-frontline').count(), 1);
    assert.equal(await p.locator('#svgViewport .gantt-frontline').count(), 1);
    assert.match(await p.textContent('#flImpactSummary'), /顺延 3 天/);
    await p.click('#btnStraightenFrontline');
    assert.equal(await days(), '23 日历天');
    await p.click('#undo');
    assert.equal(await days(), '20 日历天');

    // Feature C: Weekly / Monthly Period Sub-Schedule Slicer & SVG Export
    await p.click('#periodOpen');
    await p.click('#perWeek1');
    assert.ok(await p.locator('#periodTbody tr').count() >= 1);
    assert.match(await p.innerHTML('#periodSvgBox'), /<svg/);
    const perDl = p.waitForEvent('download', { timeout: 10000 });
    await p.click('#btnExportPeriodSvg');
    const perBytes = require('node:fs').readFileSync(await (await perDl).path());
    assert.match(perBytes.toString('utf8', 0, 1024), /期间施工进度计划/);
    await p.keyboard.press('Escape');

    // Feature D: National-Standard JGJ/T 121 Logic Doctor & 1-Click Auto-Close (+ Undo)
    await load([
      { name: '主线A', duration: 5 },
      { name: '主线B', duration: 8, predecessors: '1' },
      { name: '主线C', duration: 6, predecessors: '1, 2' },
      { name: '悬空断头支线', duration: 4, fixed_start: '2027-03-04' }
    ]);
    assert.match(await p.textContent('#auditBadge'), /项/);
    await p.click('#auditOpen');
    assert.ok(await p.locator('#auditTbody tr').count() >= 3);
    await p.click('#btnAutoFixLogic');
    assert.equal(await p.textContent('#auditBadge'), '闭合');
    await p.keyboard.press('Escape');
    await p.click('#undo');
    assert.match(await p.textContent('#auditBadge'), /项/);

    // Feature E: Back-Schedule from Target Completion Deadline (`按完工日倒排开工` + Undo)
    await load([
      { name: '基础施工', duration: 10 },
      { name: '主体安装', duration: 10, predecessors: '1' }
    ]);
    assert.equal(await days(), '20 日历天');
    await p.click('#projectOpen');
    await p.fill('#contractEnd', '2027-03-15');
    await p.dispatchEvent('#contractEnd', 'input');
    await p.click('#backSchedule');
    assert.equal(await days(), '20 日历天');
    assert.match(await p.textContent('#kpiDateSpan'), /2027-02-24.*2027-03-15/);
    await p.click('#undo');
    assert.match(await p.textContent('#kpiDateSpan'), /2027-03-01.*2027-03-20/);

    // === Verify v2.6.0 Monthly Construction Intensity, Multi-Resource Attachment, Batching Plant Sizing & Upper Grid Logic Arrows ===
    await load([
      { name: '进场交桩', duration: 5 },
      { name: '左洞开挖', duration: 50, quantity: '25000m³', predecessors: '1' },
      { name: '右洞开挖', duration: 50, quantity: '25000m³', predecessors: '1' },
      { name: '二衬台车浇筑', duration: 67, quantity: '10800m²', predecessors: '2SS+20, 3SS+20' },
      { name: '双线贯通里程碑', duration: 0, milestone: true, predecessors: '2, 3, 4' }
    ]);
    // Upper split-timeline SVG dependency arrows should render immediately
    await p.waitForFunction(() => document.querySelectorAll('#gridLinksSvg .grid-dep-arrow').length >= 4);
    await p.click('#toggleGridLinks');
    assert.equal(await p.locator('#gridLinksSvg .grid-dep-arrow').count(), 0);
    await p.click('#toggleGridLinks');
    assert.ok(await p.locator('#gridLinksSvg .grid-dep-arrow').count() >= 4);

    // Parallel critical paths detection: test a diamond 2-branch critical graph
    await load([
      { name: '开工准备', duration: 5 },
      { name: '左线掘进', duration: 35, quantity: '18000m³', predecessors: '1' },
      { name: '右线掘进', duration: 35, quantity: '18000m³', predecessors: '1' },
      { name: 'EVA防水板铺挂', duration: 67, quantity: '10800m²', predecessors: '1' },
      { name: '完工收口', duration: 0, milestone: true, predecessors: '2, 3' }
    ]);
    // Open #intensityOpen modal, attach multi-resource concrete + rebar to task 4, verify monthly breakdown & equipment sizing
    assert.match(await p.textContent('#intensityBadge'), /2维/);
    await p.click('#intensityOpen');
    assert.ok(await p.isVisible('#intensityDialog[open]'));
    await p.selectOption('#intTaskSelect', '4');
    await p.selectOption('#intAddCat', 'concrete');
    await p.fill('#intAddName', '二衬C30模筑混凝土');
    await p.fill('#intAddQty', '7200');
    await p.click('#btnIntAddRes');
    assert.match(await p.textContent('#intensityBadge'), /3维/);
    assert.equal(await p.locator('#intMonthTbody tr').count(), 3);
    assert.equal(await p.locator('#intEquipTbody tr').count(), 3);

    // Switch directly to standalone Co-Axial Construction Intensity Chart view & verify histogram bars + 375px zero-overflow
    await p.click('#btnSwitchIntensityView');
    assert.equal(await p.locator('dialog[open]').count(), 0);
    assert.equal(await p.getAttribute('[data-view=intensity]', 'aria-pressed'), 'true');
    assert.ok(await p.locator('#svgViewport .intensity-bar').count() >= 4);
    await p.selectOption('#intensityDimSelect', 'concrete');
    assert.ok(await p.locator('#svgViewport .intensity-bar[data-category=concrete]').count() >= 2);
    assert.equal(await p.locator('#svgViewport .intensity-bar[data-category=earthwork]').count(), 0);
    await p.selectOption('#intensityDimSelect', 'all');

    // Toggle Co-Axial Intensity inside Combo view (`同轴附加强度图`)
    await p.click('[data-view=combo]');
    assert.equal(await p.locator('#svgViewport .intensity-bar').count(), 0);
    await p.click('#toggleComboIntensity');
    assert.ok(await p.locator('#svgViewport .intensity-bar').count() >= 2);
    await p.click('#toggleComboIntensity');

    // === Verify v2.7.0 Six Flagship Modules (A: .gzp & BoQ, B: Peak-Shaving Leveling, C: Subnet & Refiner, D: Spacetime & Banana, E: @数字员工 NL Mutator, F: Ch4 Resource Tables) ===
    // 1. Restore full Tunnel Template, test Spacetime Slope Chart & Banana S-Curve views
    await p.click('#btnOpenAiTpl');
    await p.selectOption('#tplType', 'tunnel');
    await p.click('#btnConfirmTpl');
    await p.waitForFunction(() => document.querySelectorAll('#gridTbody tr').length >= 15);
    await p.click('[data-view=spacetime]');
    assert.ok(await p.locator('#svgViewport .spacetime-line').count() >= 6);
    assert.match(await p.textContent('#svgViewport'), /K0\+000/);
    await p.click('[data-view=banana]');
    assert.equal(await p.locator('#svgViewport .banana-envelope').count(), 1);
    assert.equal(await p.locator('#svgViewport .banana-es').count(), 1);
    assert.equal(await p.locator('#svgViewport .banana-ls').count(), 1);
    await p.click('[data-view=combo]');

    // 2. Module A: .gzp Open Archive Export & Browser Re-Import Round-Trip + BoQ Smart Matcher
    const gzpDl = p.waitForEvent('download', { timeout: 10000 });
    await p.evaluate(() => document.getElementById('btnExportGzp').click());
    const gzpBuf = require('node:fs').readFileSync(await (await gzpDl).path());
    assert.equal(gzpBuf[0], 0x50); // 'PK' zip header
    const origRows = await p.locator('#gridTbody tr').count();
    await load([{ name: '清空测试', duration: 2 }]);
    assert.equal(await p.locator('#gridTbody tr').count(), 1);
    await p.setInputFiles('#fileImportInput', { name: 'zebra_open.gzp', mimeType: 'application/octet-stream', buffer: gzpBuf });
    await p.waitForFunction(n => document.querySelectorAll('#gridTbody tr').length === n, origRows);

    await p.click('#boqOpen');
    assert.ok(await p.isVisible('#boqDialog[open]'));
    await p.click('#btnBoqDemo');
    assert.equal(await p.locator('#boqMatchTbody tr').count(), 8);
    await p.check('#chkBoqReplace');
    await p.click('#btnApplyBoqMatches');
    assert.equal(await p.locator('dialog[open]').count(), 0);

    // 3. Module B: Capacity Redline & 1-Click Peak Shaving Resource Leveling (Zero Delay!)
    await load([
      { name: '关键主线浇筑A', duration: 30, resources: [{ category: 'concrete', name: 'C30主线', unit: 'm³', quantity: 4000 }] },
      { name: '关键主线浇筑B', duration: 30, predecessors: '1', resources: [{ category: 'concrete', name: 'C30后段', unit: 'm³', quantity: 1200 }] },
      { name: '非关键挡墙浇筑', duration: 25, resources: [{ category: 'concrete', name: 'C25挡墙', unit: 'm³', quantity: 3000 }] }
    ]);
    assert.equal(await days(), '60 日历天');
    await p.click('#intensityOpen');
    assert.ok(await p.isVisible('#concreteMixSummary'));
    assert.match(await p.textContent('#concreteMixSummary'), /机制砂.*级配碎石/);
    const rlInput = p.locator('#intEquipTbody input[aria-label*="月产能红线"]').first();
    await rlInput.fill('4500');
    await rlInput.dispatchEvent('change');
    await p.click('#btnLevelIntensity');
    assert.equal(await days(), '60 日历天'); // Zero delay!
    await p.click('#btnSwitchIntensityView');
    assert.equal(await p.locator('#svgViewport .intensity-redline').count(), 1);
    assert.equal(await p.locator('#svgViewport .intensity-bar[data-over-redline="1"]').count(), 0);

    // 4. Module C: Master Schedule -> Special Plan Sub-Schedule Slicer, Restore Master & Task Refiner
    await p.click('#btnOpenAiTpl');
    await p.selectOption('#tplType', 'tunnel');
    await p.click('#btnConfirmTpl');
    await p.waitForFunction(() => document.querySelectorAll('#gridTbody tr').length >= 15);
    const masterTaskCnt = await p.locator('#gridTbody tr').count();
    await p.click('#subnetOpen');
    assert.ok(await p.isVisible('#subnetDialog[open]'));
    assert.equal(await p.locator('#subnetTbody tr').count(), 4);
    await p.locator('#subnetTbody button').nth(1).click(); // Slice 2nd WBS branch
    assert.equal(await p.locator('dialog[open]').count(), 0);
    const slicedCnt = await p.locator('#gridTbody tr').count();
    assert.ok(slicedCnt < masterTaskCnt && slicedCnt >= 3);
    assert.ok(await p.isVisible('#btnRestoreMaster'));
    await p.click('#subnetOpen');
    await p.click('#btnRefineTaskSteps');
    assert.equal(await p.locator('#gridTbody tr').count(), slicedCnt + 3);
    await p.keyboard.press('Escape');
    await p.click('#btnRestoreMaster');
    assert.equal(await p.locator('#gridTbody tr').count(), masterTaskCnt);

    // 5. Module E: `@数字员工` Natural-Language Command Bar + Undo
    const daysBeforeNl = await days();
    await p.fill('#nlCommandInput', '国庆停工7天；把二次衬砌工期压缩一半');
    await p.click('#btnNlApply');
    assert.ok(await p.isVisible('#nlDiffBanner'));
    assert.match(await p.textContent('#nlDiffBanner'), /已执行 2 项变更/);
    assert.notEqual(await days(), daysBeforeNl);
    await p.click('#undo');
    assert.equal(await days(), daysBeforeNl);

    // 6. Module F: Chapter 3 & Chapter 4 Linked Resource Configuration Tables
    await p.evaluate(() => document.getElementById('btnExportPlanMd').click());
    assert.ok(await p.isVisible('#dlgPlanMd[open]'));
    assert.match(await p.inputValue('#txtPlanMd'), /表3\.1-1[\s\S]*表4\.1-1[\s\S]*表4\.2-1[\s\S]*表4\.3-1[\s\S]*表4\.4-1/);
    await p.click('#btnPlanModeCh4');
    assert.match(await p.inputValue('#txtPlanMd'), /混凝土配套机制砂\/细骨料/);
    await p.keyboard.press('Escape');

    // Construction Domain Toolkit (Seasonal Weather Derating & TIA Claim) + Cross-Ecosystem Exports + 375px Mobile Check
    await p.click('#domainToolkitOpen');
    assert.match(await p.textContent('#domainToolkitSummary'), /索赔举证成立/);
    assert.match(await p.inputValue('#txtDomainToolkitMd'), /工期延误冲击推演（TIA）与索赔举证计算书/);
    await p.keyboard.press('Escape');

    const mmdDl = p.waitForEvent('download', { timeout: 10000 });
    await p.evaluate(() => document.getElementById('btnExportMermaid').click());
    const mmdTxt = require('node:fs').readFileSync(await (await mmdDl).path(), 'utf8');
    assert.match(mmdTxt, /^gantt\s+title /);

    const csvDl = p.waitForEvent('download', { timeout: 10000 });
    await p.evaluate(() => document.getElementById('btnExportAgileCsv').click());
    const csvTxt = require('node:fs').readFileSync(await (await csvDl).path(), 'utf8');
    assert.match(csvTxt, /Issue Type,WBS,Summary,Epic\/Phase,Assignee Role,Sprint,Story Points/);

    const icsDl = p.waitForEvent('download', { timeout: 10000 });
    await p.evaluate(() => document.getElementById('btnExportIcs').click());
    const icsTxt = require('node:fs').readFileSync(await (await icsDl).path(), 'utf8');
    assert.match(icsTxt, /BEGIN:VCALENDAR[\s\S]*BEGIN:VEVENT/);

    await load([{ name: '单行占位', duration: 1 }]);
    assert.equal(await p.locator('#gridTbody tr').count(), 1);
    await p.evaluate(() => document.getElementById('btnPasteExcel').click());
    assert.ok(await p.isVisible('#dlgPaste[open]'));
    await p.fill('#txtPasteArea', '```mermaid\n' + mmdTxt + '\n```');
    await p.click('#btnConfirmPaste');
    await p.waitForFunction(() => document.querySelectorAll('#gridTbody tr').length >= 15);

    // Mobile 375px zero-overflow check in Construction & Portal Hub
    await p.setViewportSize({ width: 375, height: 812 });
    assert.ok(await p.locator('.table-wrapper').evaluate(el => el.scrollWidth <= el.clientWidth));
    assert.ok(await p.locator('.nl-command-bar').evaluate(el => el.scrollWidth <= el.clientWidth + 1));
    await p.click('#btnBackPortal');
    assert.ok(await p.locator('#portalHub').evaluate(el => el.scrollWidth <= el.clientWidth + 2));
    await p.setViewportSize({ width: 1500, height: 900 });

    assert.deepEqual(errors,[]);
    console.log('WORKBENCH_E2E_PASSED');
  } finally { await browser.close(); }
})();
