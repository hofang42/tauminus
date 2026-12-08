// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import { GFM, parser } from "@lezer/markdown";
import type { SyntaxNode } from "@lezer/common";

const previewParser = parser.configure(GFM);
const blocks: Readonly<Record<string, string>> = {
  Document: "", Blockquote: "blockquote", BulletList: "ul", OrderedList: "ol",
  ListItem: "li", Paragraph: "p", StrongEmphasis: "strong", Emphasis: "em", Strikethrough: "del",
  Table: "table", TableHeader: "tr", TableRow: "tr", TableCell: "td",
};
const omitted = new Set(["HTMLBlock", "HTMLTag", "Comment", "CommentBlock", "Image", "LinkReference", "ProcessingInstruction", "ProcessingInstructionBlock", "TableDelimiter", "CodeInfo"]);
const markers = new Set(["HeaderMark", "EmphasisMark", "StrikethroughMark", "CodeMark", "LinkMark", "ListMark", "QuoteMark", "TaskMarker"]);

export function renderMarkdown(root: HTMLElement, source: string): void {
  const out = document.createDocumentFragment();
  function render(node: SyntaxNode, parent: ParentNode) {
    const name = node.name;
    if (omitted.has(name) || markers.has(name)) return;
    const text = source.slice(node.from,node.to);
    if (name === "HorizontalRule" || name === "HardBreak") {
      parent.append(document.createElement(name === "HardBreak" ? "br" : "hr")); return;
    }
    if (name === "CodeBlock" || name === "FencedCode" || name === "InlineCode") {
      const code = document.createElement("code");
      if (name === "InlineCode") {
        const inner = source.slice(node.firstChild!.to,node.lastChild!.from).replace(/\n/gu," ");
        code.textContent = /^ .* $/u.test(inner) && /[^ ]/u.test(inner) ? inner.slice(1,-1) : inner;
        parent.append(code);
      } else {
        code.textContent = node.getChildren("CodeText").map(n=>source.slice(n.from,n.to)).join("\n");
        const pre=document.createElement("pre"); pre.append(code); parent.append(pre);
      }
      return;
    }
    if (name === "Escape" || name === "URL" || name === "Entity") {
      parent.append(document.createTextNode(name === "Escape" ? text.slice(1) : text)); return;
    }
    let tag = blocks[name];
    if (/^(ATX|Setext)Heading[1-6]$/u.test(name)) tag = "h" + name.at(-1);
    if (name === "TableCell" && node.parent?.name === "TableHeader") tag = "th";
    const el = tag ? document.createElement(tag) : parent;
    if(tag==="th" && el instanceof HTMLTableCellElement) el.scope="col";
    const inline = !!tag && ["p","em","strong","del","td","th"].includes(tag) || !!tag?.startsWith("h") || ["Link","Autolink","Task"].includes(name);
    let pos=node.from;
    let body: HTMLElement | undefined;
    let done = false;
    for(let child=node.firstChild;child;child=child.nextSibling) {
      if(inline && pos<child.from) {
        let gap=source.slice(pos,child.from);
        if(tag?.startsWith("h")) gap=gap.trim();
        el.append(document.createTextNode(gap));
      }
      if (name === "Link" && child.name === "LinkMark" && source[child.from] === "]") { done=true;break; }
      if(name === "Table" && child.name === "TableHeader") {
        const head=document.createElement("thead");render(child,head);el.append(head);
      } else if(name==="Table" && child.name === "TableRow") {
        if(!body){body=document.createElement("tbody");el.append(body);}
        render(child,body);
      } else render(child,el);
      pos=child.to;
    }
    if(inline && !done && pos<node.to) {
      const tail=source.slice(pos,node.to);
      el.append(document.createTextNode(tag?.startsWith("h")?tail.trim():tail));
    }
    if(el!==parent && el instanceof HTMLElement) parent.append(el);
  }
  render(previewParser.parse(source).topNode,out);
  root.replaceChildren(out);
}

