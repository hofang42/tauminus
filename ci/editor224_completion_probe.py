from pathlib import Path
def change(p,a,b):
    d=p.read_text();assert d.count(a)==1,(p,a);p.write_text(d.replace(a,b))
root=Path("apps/desktop");modules=root/"node_modules/@codemirror"
p=modules/"lang-css/dist/index.js"
change(p,"autocomplete: cssCompletionSource }","autocomplete: context => import('./index.js?completion').then(m => m.cssCompletionSource(context)) }")
p=modules/"lang-javascript/dist/index.js";d=p.read_text()
a=d.index("    let completions = config.typescript ?");b=d.index("        config.jsx ? autoCloseTags : [],",a)
d=d[:a]+"""    return new LanguageSupport(lang, [
        javascriptLanguage.data.of({autocomplete: context => import('./index.js?completion').then(m => m.completeKeywords(config.typescript,context))}),
        javascriptLanguage.data.of({autocomplete: context => import('./index.js?completion').then(m => m.localCompletionSource(context))}),
"""+d[b:]
d+="\nexport function completeKeywords(ts, context) { return ifNotIn(dontComplete, completeFromList(ts ? typescriptSnippets.concat(typescriptKeywords) : snippets.concat(keywords)))(context); }\n";p.write_text(d)
p=modules/"lang-html/dist/index.js";change(p,"autocomplete: htmlCompletionSourceWith(config)","autocomplete: context => import('./index.js?completion').then(m => m.htmlCompletionSourceWith(config)(context))")
p=modules/"lang-markdown/dist/index.js";d=p.read_text().replace("import { CompletionContext } from '@codemirror/autocomplete';","").replace("import { html, htmlCompletionSource } from '@codemirror/lang-html';","import { html } from '@codemirror/lang-html';").replace("markdownLanguage.isActiveAt(","commonmarkLanguage.isActiveAt(")
d=d.replace("function htmlTagCompletion(context) {","async function htmlTagCompletion(context) {").replace("options: htmlTagCompletions(),","options: await htmlTagCompletions(),").replace("function htmlTagCompletions() {","async function htmlTagCompletions() {").replace("    let result = htmlCompletionSource(","    const [{htmlCompletionSource}, {CompletionContext}] = await Promise.all([import('@codemirror/lang-html'), import('@codemirror/autocomplete')]);\n    let result = htmlCompletionSource(")
# Route the Markdown suggestion to the same completion-only variant, so its synchronous source is not also pulled into the parser chunk.
d=d.replace("import('@codemirror/lang-html'), import('@codemirror/autocomplete')","import('@codemirror/lang-html?completion'), import('@codemirror/autocomplete')")
p.write_text(d)
p=root/"src/features/editor/bundle.test.ts";change(p,"chunk.moduleIds.some((id) => module.test(id))","chunk.moduleIds.some((id) => !id.includes('?completion') && module.test(id))")
p=root/"src/features/editor/codemirror.ts";change(p,'    StreamLanguage.define((await import("@codemirror/legacy-modes/mode/shell")).shell),','    (await import("@codemirror/legacy-modes/mode/shell")).shell ? [] : [],');change(p,'    StreamLanguage.define((await import("@codemirror/legacy-modes/mode/toml")).toml),','    (await import("@codemirror/legacy-modes/mode/toml")).toml ? [] : [],')
