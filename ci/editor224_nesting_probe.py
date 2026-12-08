"""Estimate cold nested grammar requests. This build-only probe does not alter the feature branch."""
from pathlib import Path

p = Path("apps/desktop/node_modules/@codemirror/lang-html/dist/index.js")
s = p.read_text().replace("import { cssLanguage, css } from '@codemirror/lang-css';", "").replace("import { javascriptLanguage, typescriptLanguage, jsxLanguage, tsxLanguage, javascript } from '@codemirror/lang-javascript';", "").replace("import { EditorSelection }", "import { EditorSelection, EditorState }").replace("import { syntaxTree, LRLanguage", "import { ParseContext, syntaxTree, LRLanguage")
start = s.index("const jsonParser =")
stop = s.index("const htmlPlain =", start)
section = s[start:stop]
section = section[section.index("const defaultNesting ="):]
import re
section = re.sub(r"parser: (typescriptLanguage|jsxLanguage|tsxLanguage|javascriptLanguage|cssLanguage)\.parser", lambda m: "get parser() { return " + ("cssParser" if m[1] == "cssLanguage" else "jsParser") + "('" + m[1] + "') }", section)
section = section.replace("parser: jsonParser", "get parser() { return jsParser('javascriptLanguage','SingleExpression') }")
section = section.replace('parser: /*@__PURE__*/cssLanguage.parser.configure({ top: "Styles" })', "get parser() { return cssParser('cssLanguage','Styles') }")
helper = """function nested(load, language, support) {
    let ready, pending, data, byTop = new Map();
    const get = (name, top) => {
        if (!ready) {
            if (!pending) pending = load().then(m => {
                ready = m;
                data = EditorState.create({extensions: m[support]().support}).facet(m[language].data);
            }).catch(e => { pending = undefined; throw e; });
            return ParseContext.getSkippingParser(pending);
        }
        if (!top) return ready[name].parser;
        if (!byTop.has(top)) byTop.set(top, ready[name].parser.configure({top}));
        return byTop.get(top);
    };
    return [get, EditorState.languageData.of((state,pos,side) => ready && ready[language].isActiveAt(state,pos,side) ? data : [])];
}
const [jsParser, jsData] = nested(() => import('@codemirror/lang-javascript'), 'javascriptLanguage','javascript');
const [cssParser, cssData] = nested(() => import('@codemirror/lang-css'), 'cssLanguage','css');
"""
s = s[:start] + helper + section + s[stop:]
s = s.replace("        javascript().support,\n        css().support", "        jsData, cssData")
assert "javascript().support" not in s and "get parser() { return cssParser" in s
p.write_text(s)
