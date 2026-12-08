import sys
from pathlib import Path
mode=sys.argv[1]
test=Path('apps/desktop/src/features/editor/bundle.test.ts')
if mode=='baseline':
    s=test.read_text()
    anchor='    const bytes = uncachedBytes(closure, cached);'
    s=s.replace(anchor,'    if (label === "Editor" || label === "Markdown") for (const file of closure) if (!cached.has(file)) console.log("graph",label,file.fileName,gzipSync(file.code,{level:9}).length,JSON.stringify(file.moduleIds.filter(id=>id.includes("@lezer")||id.includes("@codemirror")).map(id=>id.split("/node_modules/").at(-1))));\n'+anchor)
    test.write_text(s)
else:
    cfg=Path('apps/desktop/vite.config.ts')
    src=Path('/tmp/editor224-config')
    if not src.exists():src.write_text(cfg.read_text())
    opt=('minify: "terser", terserOptions: { compress: { passes: 3 }, format: { comments: false } },' if mode=='terser' else 'minify: "esbuild",')
    cfg.write_text(src.read_text().replace('    sourcemap: true,','    '+opt+'\n    sourcemap: true,'))
