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
    p.on('pageerror', err => { console.error(err); errors.push(err); });
    p.setDefaultTimeout(3500);
    await p.goto(pathToFileURL(path.resolve(__dirname,'../web/open-zebra.html')).href);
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

    // === Verify v2.8.0 Five Parallel Project Scheduling Domains, Role Manpower Matrix & Role Swimlane Roadmap ===
    for (const [dom, expectedTitleRe] of [
      ['software', /智能体.*RAG/],
      ['integration', /智慧园区/],
      ['research', /科研课题/],
      ['general', /制造业定制装备/],
      ['construction', /抽水蓄能.*隧洞/]
    ]) {
      await p.click(`.domain-tab[data-domain="${dom}"]`);
      assert.equal(await p.getAttribute(`.domain-tab[data-domain="${dom}"]`, 'aria-pressed'), 'true');
      assert.match(await p.innerText('#projectName'), expectedTitleRe);
      if (dom !== 'construction') {
        assert.ok(await p.locator('#svgViewport .roadmap-swimlane').count() >= 4);
        assert.ok(await p.locator('#svgViewport .roadmap-card').count() >= 6);
        assert.ok(!(await p.isVisible('#frontlineOpen')));
        assert.match(await p.innerText('#kpiPeakWorkers'), /人天/);
      } else {
        assert.ok(await p.isVisible('#frontlineOpen'));
      }
    }

    // Switch to Software/AI domain, test Role Manpower Workload Dialog + 1-Click Role Peak-Shaving + Software Report MD
    await p.click('.domain-tab[data-domain="software"]');
    await p.click('#roleOpen');
    assert.ok(await p.isVisible('#roleDialog[open]'));
    assert.ok(await p.locator('#roleTbody tr').count() >= 5);
    assert.match(await p.textContent('#roleSummary'), /人天.*人月/);
    await p.keyboard.press('Escape');

    // Test zero-delay role concurrency peak-shaving via NL command bar in Software domain
    await p.setInputFiles('#fileImportInput', {
      name: 'sw_role_test.json',
      mimeType: 'application/json',
      buffer: Buffer.from(JSON.stringify({
        meta: { domain: 'software', project_name: 'AI平台排期测试', start_date: '2027-03-01', week: '5', workweek_days: 5 },
        tasks: [
          { name: '核心网关开发A', duration: 10, role: '后端架构', workers_per_shift: 4 },
          { name: '核心联调发布B', duration: 10, predecessors: '1', role: '后端架构', workers_per_shift: 2 },
          { name: '非关键数据迁移工具', duration: 6, role: '后端架构', workers_per_shift: 3 }
        ]
      }))
    });
    await p.waitForFunction(() => document.querySelectorAll('#gridTbody tr').length === 3);
    const swDaysBefore = await days();
    await p.fill('#nlCommandInput', '后端架构并发上限设为5人；人力一键错峰平滑');
    await p.click('#btnNlApply');
    assert.equal(await days(), swDaysBefore); // Zero delay!
    await p.click('#roleOpen');
    assert.match(await p.textContent('#roleSummary'), /负荷受控/);
    await p.keyboard.press('Escape');

    await p.evaluate(() => document.getElementById('btnExportPlanMd').click());
    assert.ok(await p.isVisible('#dlgPlanMd[open]'));
    assert.match(await p.inputValue('#txtPlanMd'), /项目总体进度排期与里程碑节点表[\s\S]*累计工时\(人天\)[\s\S]*折合人月/);
    await p.keyboard.press('Escape');

    // === Verify v2.9.0 Five-Domain Practitioner Pain-Point Toolkits, White-Box Leveling Log & Mermaid/ICS/CSV Interop ===
    // 1) White-Box Explainable Leveling Log inside #roleDialog
    await p.setInputFiles('#fileImportInput', {
      name: 'sw_whitebox_lvl.json',
      mimeType: 'application/json',
      buffer: Buffer.from(JSON.stringify({
        meta: { domain: 'software', project_name: '白盒错峰验证', start_date: '2027-03-01', week: '5', workweek_days: 5, capacity_redlines: { 'role:后端架构': 5 } },
        tasks: [
          { name: '核心网关A', duration: 8, role: '后端架构', workers_per_shift: 4 },
          { name: '核心网关B', duration: 8, predecessors: '1', role: '后端架构', workers_per_shift: 2 },
          { name: '旁路脚本C', duration: 5, role: '后端架构', workers_per_shift: 3 }
        ]
      }))
    });
    await p.waitForFunction(() => document.querySelectorAll('#gridTbody tr').length === 3);
    await p.click('#roleOpen');
    await p.click('#btnLevelRoles');
    assert.ok(await p.isVisible('#roleLevelLog'));
    assert.match(await p.textContent('#roleLevelLog'), /白盒可解释错峰决策日志[\s\S]*利用原总时差 TF=/);
    await p.keyboard.press('Escape');

    // 2) Software Domain Toolkit: PERT 3-Point Calibration (`P50` & `P85`) + Bi-Weekly Sprint Capacity
    await p.click('.domain-tab[data-domain="software"]');
    assert.equal(await p.textContent('#lblDomainToolkitOpen'), 'PERT估时/Sprint');
    const swPertDaysBefore = await days();
    await p.click('#domainToolkitOpen');
    assert.ok(await p.isVisible('#domainToolkitDialog[open]'));
    assert.match(await p.textContent('#domainToolkitSummary'), /P85 高置信度对外承诺上线日/);
    assert.ok(await p.locator('#domainToolkitTbody tr').count() >= 2);
    await p.click('#btnApplyPert');
    assert.notEqual(await days(), swPertDaysBefore);
    await p.keyboard.press('Escape');
    await p.click('#undo');
    assert.equal(await days(), swPertDaysBefore);

    // 3) Integration/Bidding Domain Toolkit: `★` Redline Audit + 1-Click Blind-Bid Desensitization
    await p.click('.domain-tab[data-domain="integration"]');
    assert.equal(await p.textContent('#lblDomainToolkitOpen'), '防废标/暗标脱敏');
    await p.evaluate(() => { document.getElementById('inBuilder').value = '某某科技股份有限公司'; document.getElementById('inBuilder').dispatchEvent(new Event('input')); });
    await p.click('#domainToolkitOpen');
    assert.match(await p.textContent('#domainToolkitSummary'), /废标红线/);
    await p.click('#btnApplyBlindBid');
    assert.match(await p.textContent('#domainToolkitSummary'), /零废标红线通过/);
    assert.match(await p.inputValue('#txtDomainToolkitMd'), /近6个月社保证明/);
    await p.keyboard.press('Escape');

    // 4) Research/NSFC Domain Toolkit: `<=12m/yr` Person-Month Formal Audit + Target-Linked Direct Budget Justification
    await p.click('.domain-tab[data-domain="research"]');
    assert.equal(await p.textContent('#lblDomainToolkitOpen'), '人月红线/经费书');
    await p.click('#domainToolkitOpen');
    assert.match(await p.textContent('#domainToolkitSummary'), /12 个月\/年/);
    assert.match(await p.inputValue('#txtDomainToolkitMd'), /紧扣“目标相关性”的直接经费分项测算依据/);
    await p.keyboard.press('Escape');

    // 5) General/Mfg/Event Domain Toolkit: BOM Kitting Gate + What-If Rush Order Simulator + `T-N` Countdown
    await p.click('.domain-tab[data-domain="general"]');
    assert.equal(await p.textContent('#lblDomainToolkitOpen'), '齐套/插单/倒计时');
    const mfgRowsBefore = await p.locator('#gridTbody tr').count();
    await p.click('#domainToolkitOpen');
    assert.match(await p.textContent('#domainToolkitSummary'), /D-Day 总交付目标日/);
    assert.match(await p.inputValue('#txtDomainToolkitMd'), /T-0\(D-Day\)/);
    await p.click('#btnCommitRushOrder');
    assert.equal(await p.locator('#gridTbody tr').count(), mfgRowsBefore + 1);
    await p.keyboard.press('Escape');

    // 6) Construction Domain Toolkit: Seasonal Weather Derating + Time Impact Analysis (TIA) Claim Calculator
    await p.click('.domain-tab[data-domain="construction"]');
    assert.equal(await p.textContent('#lblDomainToolkitOpen'), '冬雨季/索赔推演');
    await p.click('#domainToolkitOpen');
    assert.match(await p.textContent('#domainToolkitSummary'), /索赔举证成立/);
    assert.match(await p.inputValue('#txtDomainToolkitMd'), /工期延误冲击推演（TIA）与索赔举证计算书/);
    await p.keyboard.press('Escape');

    // 7) Cross-Ecosystem Exports (Mermaid .mmd, Agile Jira/Feishu .csv, iCalendar .ics) + Mermaid Paste Re-Import Roundtrip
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

    // Mobile 375px check with 5-domain switcher bar, toolbar controls & NL command bar
    await p.setViewportSize({ width: 375, height: 812 });
    assert.ok(await p.locator('.domain-bar').evaluate(el => el.clientWidth <= 375));
    assert.ok(await p.locator('.table-wrapper').evaluate(el => el.scrollWidth <= el.clientWidth));
    assert.ok(await p.locator('.nl-command-bar').evaluate(el => el.scrollWidth <= el.clientWidth + 1));
    await p.setViewportSize({ width: 1500, height: 900 });

    // === Verify v3.0.0 Domain De-Worksite Polish, Inline Assignee/Fractional FTE, Effort->Duration, 2027 Holidays & Hard-Cap Auto-Queue ===
    // 1) Switch to Software domain: verify crane watermark hidden, modern SVG shown, dual KPI workdays, dynamic copy & clean roadmap cards
    await p.click('.domain-tab[data-domain="software"]');
    assert.ok(await p.locator('#kpiCraneSvg').evaluate(el => el.hasAttribute('hidden')));
    assert.ok(await p.locator('#kpiModernSvg').evaluate(el => !el.hasAttribute('hidden')));
    assert.equal(await p.textContent('#lblBtnAddTask'), '新增任务');
    assert.equal(await p.textContent('#drawingsTitle'), '视图与路线图预览');
    assert.ok(await p.isVisible('#kpiWorkDaysSub'));
    assert.match(await p.textContent('#kpiWorkDaysSub'), /净 \d+ 工作日/);
    const swRoadmapSvg = await p.innerHTML('#svgViewport');
    assert.ok(!swRoadmapSvg.includes('混合检索(RA ('), 'roadmap card must never leave half-open parenthesis before badge');

    // 2) Default Gantt split-table view directly exposes editable Role/Assignee & Workers alongside Gantt bars + Effort ÷ FTE = Duration linkage
    await p.click('#showTimeline');
    const firstLeafRow = p.locator('#gridTbody tr:has([data-col="role"]:not([disabled]))').first();
    assert.ok(await firstLeafRow.locator('[data-col="role"]').isVisible());
    assert.ok(await firstLeafRow.locator('[data-col="workers"]').isVisible());
    assert.ok(await firstLeafRow.locator('.timeline .bar').isVisible());
    await firstLeafRow.locator('[data-col="role"]').fill('张三');
    await firstLeafRow.locator('[data-col="role"]').dispatchEvent('change');
    await firstLeafRow.locator('[data-col="workers"]').fill('0.5');
    await firstLeafRow.locator('[data-col="workers"]').dispatchEvent('change');
    // Switch briefly to full table to type "4人天" in quantity column, then back to Gantt view to test changing workers auto-recalculates duration
    await p.click('#showAll');
    await firstLeafRow.locator('[data-col="qty"]').fill('4人天');
    await firstLeafRow.locator('[data-col="qty"]').dispatchEvent('change');
    assert.equal(await firstLeafRow.locator('[data-col="dur"]').inputValue(), '8'); // 4 person-days ÷ 0.5 FTE = 8 workdays
    await p.click('#showTimeline');
    await firstLeafRow.locator('[data-col="workers"]').fill('2');
    await firstLeafRow.locator('[data-col="workers"]').dispatchEvent('change');
    assert.equal(await firstLeafRow.locator('[data-col="dur"]').inputValue(), '2'); // 4 person-days ÷ 2 FTE = 2 workdays

    // 3) Import CSV in Software mode: must stay in Software domain (no jump to construction) and preserve Role + fractional FTE (0.5 / 0.8)
    const v30Csv = [
      '任务名称,工期,前置,负责角色,人数',
      'Sprint启动会,1,,产品/PM,1',
      '核心支付网关,10,1,后端架构,2',
      '核心账务引擎,10,1,后端架构,2',
      '兼职巡检脚本A,10,1,张三,0.5',
      '兼职巡检脚本B,10,1,张三,0.8'
    ].join('\n');
    await p.setInputFiles('#fileImportInput', {
      name: 'team_sprint_v30.csv',
      mimeType: 'text/csv',
      buffer: Buffer.from(v30Csv, 'utf8')
    });
    await p.waitForFunction(() => document.querySelectorAll('#gridTbody tr').length === 5);
    assert.equal(await p.getAttribute('.domain-tab[data-domain="software"]', 'aria-pressed'), 'true');
    assert.ok(await p.locator('#kpiCraneSvg').evaluate(el => el.hasAttribute('hidden')));
    assert.equal(await p.locator('#gridTbody tr').nth(1).locator('[data-col="role"]').inputValue(), '后端架构');
    assert.equal(await p.locator('#gridTbody tr').nth(3).locator('[data-col="role"]').inputValue(), '张三');
    assert.equal(await p.locator('#gridTbody tr').nth(3).locator('[data-col="workers"]').inputValue(), '0.5');
    assert.equal(await p.locator('#gridTbody tr').nth(4).locator('[data-col="workers"]').inputValue(), '0.8');

    // 4) Work Calendar dialog: domain-clean title + 1-click 2027 China statutory holidays & makeup workdays preset (idempotent merge)
    await p.click('#controlOpen');
    assert.equal(await p.textContent('#ctrlTitleStrong'), '项目工作日历与基线偏差');
    await p.click('#btnClearHolidays');
    assert.equal((await p.inputValue('#breaks')).trim(), '');
    await p.click('#btnPreset2027Shift');
    const breaksOnce = (await p.inputValue('#breaks')).trim();
    assert.match(breaksOnce, /2027-10-01~2027-10-07/);
    assert.match(breaksOnce, /\+2027-10-09/);
    await p.click('#btnPreset2027Shift');
    assert.equal((await p.inputValue('#breaks')).trim(), breaksOnce); // Idempotent!
    await p.click('#btnClearHolidays');
    await p.click('#ctrlApply');

    // 5) Dual-Mode Manpower Leveling: Individual collision ("分身撞车") + Mode 1 Gap List (TF=0) + Mode 2 Hard-Cap Auto-Queue + Ctrl+Z Undo
    const preQueueDays = await days();
    await p.click('#roleOpen');
    assert.match(await p.textContent('#roleTbody'), /分身撞车/); // 张三 0.5 + 0.8 = 1.3 FTE > 1.0!
    const capInput = p.locator('#roleTbody input[aria-label="后端架构并发人数上限"]');
    await capInput.fill('2');
    await capInput.dispatchEvent('change');
    // Mode 1: Lock deadline -> TF=0 critical parallel tasks cannot shift without delay, must output 《人力缺口协调清单》
    await p.click('#btnLevelRoles');
    assert.equal(await days(), preQueueDays);
    assert.ok(await p.isVisible('#roleLevelLog'));
    assert.match(await p.textContent('#roleLevelLog'), /人力缺口协调清单/);
    // Mode 2: Lock headcount hard cap -> auto-queues colliding tasks (both 后端架构<=2 and 张三<=1), extends finish date to true deliverable date
    await p.click('#btnQueueHardCapRoles');
    const postQueueDays = await days();
    assert.notEqual(postQueueDays, preQueueDays);
    assert.match(await p.textContent('#roleLevelLog'), /真实可交付日为/);
    assert.match(await p.textContent('#roleSummary'), /负荷受控/);
    await p.keyboard.press('Escape');
    // Ctrl+Z undo restores original parallel schedule cleanly
    await p.keyboard.press('Control+z');
    assert.equal(await days(), preQueueDays);

    // 6) 375px mobile viewport in Software mode (with show-manpower active on desktop) must still have zero horizontal overflow
    await p.setViewportSize({ width: 375, height: 812 });
    assert.ok(await p.locator('.table-wrapper').evaluate(el => el.scrollWidth <= el.clientWidth));
    await p.setViewportSize({ width: 1500, height: 900 });

    assert.deepEqual(errors,[]);
    console.log('WORKBENCH_E2E_PASSED');
  } finally { await browser.close(); }
})();
