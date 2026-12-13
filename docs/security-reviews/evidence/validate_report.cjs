// Run from the repository root: node docs/security-reviews/evidence/validate_report.cjs
// Uses the Playwright installation of the e2e suite.
const {chromium}=require('../../../testing-vms/e2e/node_modules/@playwright/test');
const fs=require('fs'),path=require('path');
const report=path.resolve(__dirname,'../opendeploy-security-report.html');
(async()=>{
 const browser=await chromium.launch({headless:true});
 try {
  const page=await browser.newPage({viewport:{width:1440,height:1000}});
  const errors=[],remote=[];
  page.on('pageerror',x=>errors.push(x.message));
  page.on('request',r=>{if(/^https?:/.test(r.url()))remote.push(r.url())});
  await page.goto('file://'+report);
  const desktop=await page.evaluate(()=>({width:innerWidth,scrollWidth:document.documentElement.scrollWidth,findings:document.querySelectorAll('.finding').length,indexed:document.querySelectorAll('#summary tbody tr').length}));
  if(!desktop.findings||desktop.findings!==desktop.indexed)throw Error('Finding count '+desktop.findings+' != index '+desktop.indexed);
  for(const sev of ['medium','low']){
   await page.selectOption('#severity',sev);
   const shown=await page.locator('.finding:visible').count();
   const want=await page.locator('.finding[data-severity="'+sev+'"]').count();
   if(!want||shown!==want)throw Error(sev+' filter: '+shown+' != '+want);
  }
  await page.selectOption('#severity','');
  await page.fill('#search','not-a-finding-abcdef');
  if(!await page.locator('#empty').isVisible())throw Error('Empty state failed');
  await page.evaluate(()=>location.hash='SEC-18');
  await page.waitForFunction(()=>!document.getElementById('SEC-18').hidden);
  await page.fill('#search','epoch timestamp');
  if(await page.locator('.finding:visible').count()!==1)throw Error('Search failed');
  await page.fill('#search','');
  const links=await page.evaluate(()=>Array.from(document.querySelectorAll('a[href]')).map(a=>a.getAttribute('href')));
  for(const href of links){
   if(href.startsWith('#')){if(!await page.locator(href).count())throw Error('Missing anchor '+href)}
   else if(!/^[a-z]+:/.test(href)&&!fs.existsSync(path.resolve(path.dirname(report),href)))throw Error('Missing local link '+href)
  }
  await page.selectOption('#severity','low');
  await page.emulateMedia({media:'print'});
  const printVisible=await page.locator('.finding:visible').count();
  if(printVisible!==desktop.findings)throw Error('Print should include every finding: '+printVisible);
  await page.emulateMedia({media:'screen'});
  await page.selectOption('#severity','');
  await page.setViewportSize({width:390,height:844});
  const mobile=await page.evaluate(()=>({width:innerWidth,scrollWidth:document.documentElement.scrollWidth}));
  if(mobile.scrollWidth>mobile.width||desktop.scrollWidth>desktop.width)throw Error('Page overflow');
  if(errors.length||remote.length)throw Error('Page errors or external network requests: '+JSON.stringify({errors,remote}));
  console.log(JSON.stringify({desktop,mobile,printVisible,filters:'passed',search:'passed',localLinks:'passed',pageErrors:errors,remoteRequests:remote}));
 } finally {await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
