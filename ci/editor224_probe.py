import sys
from pathlib import Path
mode=sys.argv[1]
test=Path('apps/desktop/src/features/editor/bundle.test.ts')
if mode=='baseline':
    s=test.read_text()
    anchor='    const bytes = uncachedBytes(closure, cached);'
    s=s.replace(anchor,'    if (label === "Editor" || label === "Markdown") for (const file of closure) if (!cached.has(file)) console.log("graph",label,file.fileName,gzipSync(file.code,{level:9}).length,JSON.stringify(file.moduleIds.filter(id=>id.includes("@lezer")||id.includes("@codemirror")).map(id=>id.split("/node_modules/").at(-1))));\n'+anchor)
    marker='  expect(languageChunks.size,'
    extra=r'''  const preview = importedRoot(new Set([store]), /features\/editor\/markdown-preview\.ts$/u);
  const previewFiles = staticClosure([preview], byFile);
  const markdown = staticClosure([importedRoot(withEditor, LANGUAGES[6]![1])], byFile);
  console.log("startup JS gzip", uncachedBytes(startup, new Set()));
  console.log("preview gzip with editor", uncachedBytes(previewFiles, cached));
  console.log("Markdown with preview incremental gzip", uncachedBytes(new Set([...markdown, ...previewFiles]), cached));
  console.log("cold startup and Markdown with preview gzip", uncachedBytes(new Set([...cached, ...markdown, ...previewFiles]), new Set()));
  for (const c of previewFiles) console.log("preview asset", c.fileName, gzipSync(c.code,{level:9}).length);
'''
    s=s.replace("build: { write: false }","build: { write: true, outDir: '/tmp/tauminus-224-journeys' }")
    extra += '''  console.log("editor facade", editor.exports);
  const fs = await import("node:fs/promises");
  await fs.writeFile("/tmp/tauminus-224-journeys/boundaries.json", JSON.stringify({
    editor: editor.fileName, preview: preview.fileName,
    startup: [...startup].map(c=>c.fileName),
    sizes: Object.fromEntries(chunks.map(c=>[c.fileName, gzipSync(c.code,{level:9}).byteLength]))
  }));
'''
    test.write_text(s.replace(marker, extra+marker))
else:
    cfg=Path('apps/desktop/vite.config.ts')
    src=Path('/tmp/editor224-config')
    if not src.exists():src.write_text(cfg.read_text())
    opt=('minify: "terser", terserOptions: { compress: { passes: 3 }, format: { comments: false } },' if mode=='terser' else 'minify: "esbuild",')
    cfg.write_text(src.read_text().replace('    sourcemap: true,','    '+opt+'\n    sourcemap: true,'))
