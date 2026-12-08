import { readFile, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { chromium } from "playwright";

const dir = "/tmp/tauminus-224-journeys/";
const graph = JSON.parse(await readFile(dir + "boundaries.json", "utf8"));
const server = createServer(async (req, res) => {
  if (req.url === "/") {
    res.setHeader("Content-Type", "text/html");
    return res.end("<!doctype html><div id='editor'></div><article></article>");
  }
  if (!req.url.startsWith("/assets/") || req.url.includes("..")) return res.writeHead(404).end();
  try {
    res.setHeader("Content-Type", "text/javascript");
    res.end(await readFile(dir + req.url.slice(1)));
  } catch { res.writeHead(404).end(); }
});
await new Promise(resolve => server.listen(0,"127.0.0.1",resolve));
const browser = await chromium.launch();
function bytes(files) { return [...new Set(files)].reduce((n,f)=>n+graph.sizes[f],0); }
const variants = { plain: "", html: "<section>Some text</section>", script: "<script>const total = 42;</script>", style: "<style>.sample { color: red; }</style>", both: "<script>const total = 42;</script>\n\n<style>.sample { color: red; }</style>", edit: "" };
try {
  const probe = await browser.newPage();
  await probe.goto("http://127.0.0.1:"+server.address().port);
  const fixtures = JSON.parse(await readFile("ci/editor224_preview_cases.json","utf8"));
  const observed = await probe.evaluate(async ({fixtures, graph}) => {
    const {renderMarkdown} = await import("/"+graph.preview);
    const article = document.querySelector("article");
    return Object.fromEntries(Object.entries(fixtures).map(([key,source])=>{
      renderMarkdown(article,source);
      return [key,article.innerHTML];
    }));
  }, {fixtures,graph});
  const reference = "/tmp/tauminus-224-preview-reference.json";
  if(process.env.REFERENCE_PREVIEW === "1") await writeFile(reference,JSON.stringify(observed));
  else {
    const initial=JSON.parse(await readFile(reference,"utf8"));
    for(const [key,html] of Object.entries(observed)) if(html !== initial[key]) console.log("PREVIEW DIFFERENCE",key,JSON.stringify({old:initial[key],new:html}));
  }
  await probe.close();
  for (const [label, markup] of Object.entries(variants)) {
    const page = await browser.newPage();
    const files = new Set();
    page.on("request", req => {
      const file = new URL(req.url()).pathname.slice(1);
      if (Object.hasOwn(graph.sizes,file)) files.add(file);
    });
    await page.goto("http://127.0.0.1:"+server.address().port);
    const text = "# Report\n\n"+markup;
    await page.evaluate(async ({graph,text}) => {
      const core = await import("/"+graph.editor);
      const state = core.createDocument({text, label:"Edit readme.md", readOnly:false, indent:{width:2,tabs:false},save(){}});
      window.view = core.mountView(document.querySelector("#editor"),state,()=>{});
      window.core = core;
    }, {graph,text});
    const editor = [...files];
    await page.evaluate(async ({graph,text}) => {
      window.view.dispatch({effects:await window.core.languageEffect("markdown")});
      const {renderMarkdown} = await import("/"+graph.preview);
      renderMarkdown(document.querySelector("article"),text);
    }, {graph,text});
    await page.waitForFunction(()=>document.querySelector("article h1")?.textContent==="Report");
    await page.waitForFunction(()=>document.querySelector(".cm-line span") !== null);
    const opened = [...files];
    if(label==="edit"){
      await page.locator(".cm-content").focus();
      await page.keyboard.press("Control+End");
      await page.keyboard.insertText(variants.both);
    }
    if(markup.includes("<script>") || label==="edit")
      await page.waitForFunction(()=>[...document.querySelectorAll(".cm-line span")].some(s=>s.textContent==="const"));
    if(markup.includes("<style>") || label==="edit")
      await page.waitForFunction(()=>[...document.querySelectorAll(".cm-line span")].some(s=>s.textContent==="color"));
    await page.waitForLoadState("networkidle");
    console.log("JOURNEY", label, JSON.stringify({
      editor:bytes(editor.filter(f=>!graph.startup.includes(f))),
      incremental:bytes([...files].filter(f=>!editor.includes(f)&&!graph.startup.includes(f))),
      editIncrement:label==="edit"?bytes([...files].filter(f=>!opened.includes(f))):0,
      total:bytes([...graph.startup,...files]),files:[...files]
    }));
    await page.close();
  }
} finally {await browser.close();server.close();}
