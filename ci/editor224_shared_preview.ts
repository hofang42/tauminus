// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import { GFM, parser } from "@lezer/markdown";
import type { SyntaxNode } from "@lezer/common";

const strike = {resolve:"Strikethrough",mark:"StrikethroughMark"};
const singleStrike = {parseInline:[{name:"SingleStrike",after:"Strikethrough",parse(cx:any,next:number,pos:number){
  if(next!==126 || cx.char(pos-1)===126 || cx.char(pos+1)===126) return -1;
  const before=cx.slice(pos-1,pos), after=cx.slice(pos+1,pos+2);
  return cx.addDelimiter(strike,pos,pos+1,/\S/u.test(after),/\S/u.test(before));
}}]};
const previewParser = parser.configure([GFM,singleStrike]);
const blocks: Readonly<Record<string, string>> = {
  Document: "", Blockquote: "blockquote", BulletList: "ul", OrderedList: "ol",
  ListItem: "li", Paragraph: "p", StrongEmphasis: "strong", Emphasis: "em", Strikethrough: "del",
  Table: "table", TableHeader: "tr", TableRow: "tr", TableCell: "td",
};
const omitted = new Set(["HTMLBlock", "HTMLTag", "Comment", "CommentBlock", "Image", "LinkReference", "ProcessingInstruction", "ProcessingInstructionBlock", "TableDelimiter", "CodeInfo"]);
const markers = new Set(["HeaderMark", "EmphasisMark", "StrikethroughMark", "CodeMark", "LinkMark", "ListMark", "QuoteMark", "TaskMarker"]);

export function renderMarkdown(root: HTMLElement, source: string): void {
  const out = document.createDocumentFragment();
  const tree=previewParser.parse(source), refs=new Set<string>();
  const label=(s:string)=>s.replace(/^\[|\]$/gu,"").replace(/\s+/gu," ").toLowerCase();
  tree.iterate({enter(n){ if(n.name==="LinkReference"){const ref=n.node.getChild("LinkLabel");if(ref)refs.add(label(source.slice(ref.from,ref.to)));} }});
  function render(node: SyntaxNode, parent: ParentNode, inCell=false) {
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
        const normalized=/^ .* $/u.test(inner) && /[^ ]/u.test(inner) ? inner.slice(1,-1) : inner;
        code.textContent = inCell ? normalized.replace(/\\\|/gu,"|") : normalized;
        parent.append(code);
      } else {
        code.textContent = node.getChildren("CodeText").map(n=>source.slice(n.from,n.to)).join("");
        const pre=document.createElement("pre"); pre.append(code); parent.append(pre);
      }
      return;
    }
    if (name === "Escape" || name === "URL" || name === "Entity") {
      parent.append(document.createTextNode(name === "Escape" ? text.slice(1) : text)); return;
    }
    let tag = blocks[name];
    if(name==="Link" && !node.getChild("URL") && !text.includes("](")){
      const ref=node.getChild("LinkLabel"), key=ref?source.slice(ref.from,ref.to):text;
      if(!refs.has(label(key))){parent.append(document.createTextNode(text));return;}
    }
    if(name==="TableHeader" || name==="TableRow"){
      if(!(parent instanceof HTMLTableSectionElement)) return;
      const row=parent.insertRow(),head=name==="TableHeader";
      const cells=node.getChildren("TableCell");
      const marks=node.getChildren("TableDelimiter").map(m=>m.from);
      if(marks[0] === node.from) marks.shift();
      if(marks.at(-1) === node.to-1) marks.pop();
      const width=head?marks.length+1:parent.closest("table")?.tHead?.rows[0]?.cells.length;
      let i=0, start=node.from;
      for(let col=0;col<(width??marks.length+1);col++){
        const end=marks[col]??node.to;
        const cell=document.createElement(head?"th":"td");if(head)cell.scope="col";
        const data=cells[i];
        if(data && start<=data.from && data.from<end){render(data,cell,true);i++;}
        row.append(cell);start=end+1;
      }
      return;
    }
    if(name==="TableCell" || (name==="Paragraph" && node.parent?.name==="ListItem" && !/\n\s*\n/u.test(source.slice(node.parent.parent!.from,node.parent.parent!.to)))) tag="";
    if (/^(ATX|Setext)Heading[1-6]$/u.test(name)) tag = "h" + name.at(-1);
    const el = tag ? document.createElement(tag) : parent;
    if(tag==="th" && el instanceof HTMLTableCellElement) el.scope="col";
    const inline = !!tag && ["p","em","strong","del","td","th"].includes(tag) || !!tag?.startsWith("h") || ["Paragraph","TableCell","Link","Autolink","Task"].includes(name);
    let pos=node.from;
    let body: HTMLElement | undefined;
    let done = false;
    for(let child=node.firstChild;child;child=child.nextSibling) {
      if(inline && pos<child.from) {
        let gap=source.slice(pos,child.from);
        if(tag?.startsWith("h") && child.prevSibling?.name==="HeaderMark") gap=gap.trimStart();
        if(tag?.startsWith("h") && child.name==="HeaderMark") gap=gap.trimEnd();
        el.append(document.createTextNode(gap));
      }
      if (name === "Link" && child.name === "LinkMark" && source[child.from] === "]") { done=true;break; }
      if(name === "Table" && child.name === "TableHeader") {
        const head=document.createElement("thead");render(child,head);el.append(head);
      } else if(name==="Table" && child.name === "TableRow") {
        if(!body){body=document.createElement("tbody");el.append(body);}
        render(child,body);
      } else render(child,el,inCell);
      pos=child.to;
      if((child.name==="TaskMarker" || child.name==="QuoteMark") && source[pos]===" ")pos++;
    }
    if(inline && !done && pos<node.to) {
      const tail=source.slice(pos,node.to);
      el.append(document.createTextNode(tag?.startsWith("h") && node.lastChild?.name==="HeaderMark"?tail.trimStart():tail));
    }
    if(el!==parent && el instanceof HTMLElement) parent.append(el);
  }
  render(tree.topNode,out);
  root.replaceChildren(out);
}

