// Help page: the README that ships with the build, rendered read-only.
// `?raw` keeps a single source of truth — the same file a user sees in the
// repository — and the build fails if it disappears.
import readme from '../../README.md?raw'

type Block =
  | { kind: 'heading'; level: number; text: string }
  | { kind: 'code'; text: string }
  | { kind: 'list'; ordered: boolean; items: string[] }
  | { kind: 'paragraph'; text: string }

const isFence = (line: string) => line.trimStart().startsWith('```')

/// Splits the markdown into the handful of blocks this application's README
/// actually uses: headings, fenced code, lists and paragraphs. Anything else
/// stays inside a paragraph — a small parser is easier to keep honest than a
/// full markdown dependency for one page.
export function parseMarkdown(source: string): Block[] {
  const blocks: Block[] = []
  const lines = source.replace(/\r\n/g, '\n').split('\n')
  let index = 0
  while (index < lines.length) {
    const line = lines[index]
    if (!line.trim()) {
      index += 1
      continue
    }
    if (isFence(line)) {
      const body: string[] = []
      index += 1
      while (index < lines.length && !isFence(lines[index])) {
        body.push(lines[index])
        index += 1
      }
      index += 1
      blocks.push({ kind: 'code', text: body.join('\n') })
      continue
    }
    const heading = /^(#{1,6})\s+(.*)$/.exec(line)
    if (heading) {
      blocks.push({ kind: 'heading', level: heading[1].length, text: heading[2] })
      index += 1
      continue
    }
    const bullet = /^\s*[-*]\s+(.*)$/.exec(line)
    const ordered = /^\s*\d+\.\s+(.*)$/.exec(line)
    if (bullet || ordered) {
      const items: string[] = []
      const matcher = bullet ? /^\s*[-*]\s+(.*)$/ : /^\s*\d+\.\s+(.*)$/
      while (index < lines.length) {
        const item = matcher.exec(lines[index])
        if (item) {
          items.push(item[1])
          index += 1
          continue
        }
        // A wrapped line belongs to the previous item.
        if (lines[index].trim() && /^\s{2,}/.test(lines[index]) && items.length) {
          items[items.length - 1] += ' ' + lines[index].trim()
          index += 1
          continue
        }
        break
      }
      blocks.push({ kind: 'list', ordered: Boolean(ordered), items })
      continue
    }
    const paragraph: string[] = []
    while (
      index < lines.length &&
      lines[index].trim() &&
      !isFence(lines[index]) &&
      !/^(#{1,6})\s+/.test(lines[index]) &&
      !/^\s*[-*]\s+/.test(lines[index])
    ) {
      paragraph.push(lines[index].trim())
      index += 1
    }
    blocks.push({ kind: 'paragraph', text: paragraph.join(' ') })
  }
  return blocks
}

/// Inline `code`, **bold** and [links](url); everything else is literal text,
/// so no HTML from the source can end up in the DOM.
export function renderInline(text: string, keyPrefix: string) {
  const parts = text.split(/(`[^`]+`|\*\*[^*]+\*\*|\[[^\]]+\]\([^)]+\))/g)
  return parts.filter(Boolean).map((part, index) => {
    const key = `${keyPrefix}-${index}`
    if (part.startsWith('`') && part.endsWith('`') && part.length > 2) {
      return <code key={key}>{part.slice(1, -1)}</code>
    }
    if (part.startsWith('**') && part.endsWith('**') && part.length > 4) {
      return <strong key={key}>{part.slice(2, -2)}</strong>
    }
    const link = /^\[([^\]]+)\]\(([^)]+)\)$/.exec(part)
    if (link) {
      const external = /^https?:/i.test(link[2])
      return (
        <a key={key} href={link[2]} target={external ? '_blank' : undefined} rel="noreferrer">
          {link[1]}
        </a>
      )
    }
    return part
  })
}

export default function Help({ source }: { source?: string }) {
  const blocks = parseMarkdown(source ?? readme)
  return (
    <section className="help" aria-label="Справка">
      {blocks.map((block, index) => {
        const key = `block-${index}`
        switch (block.kind) {
          case 'heading': {
            const Tag = (`h${Math.min(block.level + 1, 6)}`) as 'h2' | 'h3' | 'h4' | 'h5' | 'h6'
            return <Tag key={key}>{renderInline(block.text, key)}</Tag>
          }
          case 'code':
            return (
              <pre key={key} className="helpCode">
                <code>{block.text}</code>
              </pre>
            )
          case 'list': {
            const Tag = block.ordered ? 'ol' : 'ul'
            return (
              <Tag key={key} className="helpList">
                {block.items.map((item, itemIndex) => (
                  <li key={`${key}-${itemIndex}`}>{renderInline(item, `${key}-${itemIndex}`)}</li>
                ))}
              </Tag>
            )
          }
          default:
            return <p key={key}>{renderInline(block.text, key)}</p>
        }
      })}
    </section>
  )
}
