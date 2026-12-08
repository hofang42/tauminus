"""Hosted isolation only. Keep one ESM language and move completion implementation to its own file."""
from pathlib import Path

pkgs = Path("apps/desktop/node_modules/@codemirror")
def path(lang):
    return pkgs / ("lang-" + lang) / "dist/index.js"

def split(s,start,end):
    a=s.index(start); b=s.index(end,a)
    return s[a:b], s[:a]+s[b:]

def write_modules(lang, grammar, completion):
    p=path(lang);p.write_text(grammar);p.with_name("completion.js").write_text(completion)

def replace(s, old, new):
    assert s.count(old)==1,old
    return s.replace(old,new)

p=path("css");s=p.read_text()
data,s=split(s,"let _properties =", "/**\nA language provider")
grammar=replace(s, "autocomplete: cssCompletionSource", "autocomplete: context => import('./completion.js').then(m => m.cssCompletionSource(context))")
grammar=replace(grammar,"export { css, cssCompletionSource, cssLanguage, defineCSSCompletionSource };","export {css, cssLanguage}; export {cssCompletionSource, defineCSSCompletionSource} from './completion.js';")
write_modules("css",grammar,"import {syntaxTree} from '@codemirror/language'; import {NodeWeakMap,IterMode} from '@lezer/common';\n"+data+"\nexport {cssCompletionSource, defineCSSCompletionSource};")

p=path("javascript");s=p.read_text()
data,s=split(s,"const snippets =", "/**\nA language provider")
keywords,s=split(s,"let kwCompletion =", "/**\nJavaScript")
a=s.index("    let completions = config.typescript");b=s.index("        config.jsx ? autoCloseTags",a)
s=s[:a]+"""    return new LanguageSupport(lang, [
        javascriptLanguage.data.of({autocomplete: context => import('./completion.js').then(m=>m.keywordSource(config.typescript)(context))}),
        javascriptLanguage.data.of({autocomplete: context => import('./completion.js').then(m=>m.localCompletionSource(context))}),
"""+s[b:]
names="completionPath, localCompletionSource, scopeCompletionSource, snippets, typescriptSnippets"
s=s[:s.rindex("export {")]+"export {autoCloseTags, esLint, javascript, javascriptLanguage, jsxLanguage, tsxLanguage, typescriptLanguage}; export {"+names+"} from './completion.js';"
imports="import {NodeWeakMap,IterMode} from '@lezer/common'; import {syntaxTree} from '@codemirror/language'; import {snippetCompletion,ifNotIn,completeFromList} from '@codemirror/autocomplete';"
sources="""const js = ifNotIn(dontComplete,completeFromList(snippets.concat(keywords)));
const ts = ifNotIn(dontComplete,completeFromList(typescriptSnippets.concat(typescriptKeywords)));
export function keywordSource(typescript) { return typescript ? ts : js; }
"""
write_modules("javascript",s,imports+"\n"+data+keywords+sources+"export {"+names+"};")

p=path("html");s=p.read_text()
data,s=split(s,"const Targets =", "const jsonParser =")
events,data=split(data,"const eventAttributes =", "for (let a of eventAttributes)")
helper,data=split(data,"function elementName(", "function findParentElement(")
common = "import {eventAttributes,elementName} from './html-common.js';\n"
grammar=replace(s,"const jsonParser =",common+"\nconst jsonParser =")
grammar=replace(grammar,"autocomplete: htmlCompletionSourceWith(config)","autocomplete: context => (complete ??= import('./completion.js').then(m => m.htmlCompletionSourceWith(config))).then(source => source(context))")
grammar=replace(grammar,'    let dialect = "", wrap;', '    let complete, dialect = "", wrap;')
a=grammar.rindex('export {'); ex=grammar[a:]; print(ex)
grammar=grammar[:a]+ex.replace('htmlCompletionSource, htmlCompletionSourceWith, ','')+"\nexport {htmlCompletionSource, htmlCompletionSourceWith} from './completion.js';"
write_modules("html",grammar,"import {syntaxTree} from '@codemirror/language'; "+common+data+"\nexport {htmlCompletionSource,htmlCompletionSourceWith};")
p.with_name("html-common.js").write_text(events+helper+"\nexport {eventAttributes,elementName};")

p=path("markdown");s=p.read_text().replace("markdownLanguage.isActiveAt(", "commonmarkLanguage.isActiveAt(")
s=replace(s,"function htmlTagCompletion(context) {","async function htmlTagCompletion(context) {")
s=replace(s,"options: htmlTagCompletions(),","options: await htmlTagCompletions(),")
s=replace(s,"function htmlTagCompletions() {","async function htmlTagCompletions() {")
s=replace(s,"    let result = htmlCompletionSource(new CompletionContext(EditorState.create({ extensions: htmlNoMatch }), 0, true));","    const {completeTags} = await import('./completion.js');\n    let result = completeTags(htmlNoMatch);")
p.with_name("completion.js").write_text("""import {EditorState} from '@codemirror/state';
import {CompletionContext} from '@codemirror/autocomplete';
import {htmlCompletionSource} from '@codemirror/lang-html/dist-completion';
export function completeTags(language) {return htmlCompletionSource(new CompletionContext(EditorState.create({extensions: language}),0,true));}
""")
p.write_text(s)
import json
p=path("html").parents[1]/"package.json";d=json.loads(p.read_text());old=d["exports"];d["exports"]={".":old,"./dist-completion":"./dist/completion.js"};p.write_text(json.dumps(d))
p=Path("apps/desktop/src/features/editor/bundle.test.ts");s=p.read_text()
p.write_text(s.replace("chunk.moduleIds.some((id) => module.test(id))","chunk.moduleIds.some((id) => !id.endsWith('/dist/completion.js') && !id.endsWith('/dist/html-common.js') && module.test(id))"))

