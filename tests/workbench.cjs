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
    const load = tasks => p.setInputFiles('#fileImportInput', {
      name:'test.json',mimeType:'application/json',
      buffer:Buffer.from(JSON.stringify({meta:{project_name:'施工进度计划',start_date:'2027-03-01'},tasks}))
    });
    const tasks = [2,10,3].map((duration,i)=>({duration,name:['开挖','基础','回填'][i],predecessors:i?String(i):''}));
    await load(tasks);
    const days = () => p.textContent('#kpiTotalDays');
    assert.equal(await days(),'15 日历天');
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
    assert.deepEqual(errors,[]);
  } finally { await browser.close(); }
})();
