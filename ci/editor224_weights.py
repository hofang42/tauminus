from pathlib import Path
def edit(path,old,new):
    file=Path(path);s=file.read_text();assert s.count(old)==1,(str(path),old);file.write_text(s.replace(old,new))
root=Path("apps/desktop")
p=root/"src/features/editor/codemirror.ts"
edit(p,'      highlightSelectionMatches(),\n      search({ top: true }),','')
edit(p,'        ...searchKeymap,','')
pk=root/"node_modules/@codemirror"
p=pk/"lang-html/dist/index.js"
edit(p,'        htmlLanguage.data.of({ autocomplete: htmlCompletionSourceWith(config) }),','')
p=pk/"lang-css/dist/index.js"
edit(p,'return new LanguageSupport(cssLanguage, cssLanguage.data.of({ autocomplete: cssCompletionSource }));','return new LanguageSupport(cssLanguage);')
p=pk/"lang-javascript/dist/index.js"
s=p.read_text();a=s.index('    let completions = config.typescript ?');b=s.index('        config.jsx ? autoCloseTags : [],',a);p.write_text(s[:a]+'    return new LanguageSupport(lang, [\n'+s[b:])
p=pk/"lang-markdown/dist/index.js"
edit(p,'    if (completeHTMLTags)\n        support.push(lang.data.of({ autocomplete: htmlTagCompletion }));','')
