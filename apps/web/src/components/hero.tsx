import Link from 'fumadocs-core/link';
import type { CSSProperties } from 'react';
import heroShot from '../../assets/shots/downloads-dark.webp';
import { DownloadButton } from '@/components/download';
import { formatDate, num, stats } from '@/lib/stats';

const latest = stats.latest;
const version = latest?.tag.replace(/^v/, '') ?? '';
const plural = (n: number, one: string) => `${num(n)} ${one}${n === 1 ? '' : 's'}`;

// The three rows that are downloading in the capture: their rule's top edge and the share already drawn.
const moving = [
  { top: '24.69%', from: '10%', dur: '9s' },
  { top: '28.66%', from: '19%', dur: '7s' },
  { top: '32.63%', from: '14%', dur: '11s' },
];

function StatsLine() {
  const parts: string[] = [];
  if (stats.stars) parts.push(plural(stats.stars, 'star'));
  if (latest) {
    parts.push(`${latest.tag} released ${formatDate(latest.published_at)}`);
    parts.push(plural(stats.total_downloads, 'download'));
  } else {
    parts.push('first release coming soon');
  }
  const line = parts.join(', ');
  return <p className="quiet tab">{line[0].toUpperCase() + line.slice(1)}</p>;
}

function BuildFromSource() {
  return (
    <Link className="btn" href="/docs/building-from-source">
      Build from source
    </Link>
  );
}

export function Hero() {
  return (
    <section className="wrap hero">
      <div>
        <h1>Every download, kept in order.</h1>
        <p className="lede">
          Paste a link, pick a preset, get a correctly named file. A native desktop app for anything yt-dlp
          supports, on Windows, macOS and Linux.
        </p>
        {latest?.assets.length ? <DownloadButton assets={latest.assets} version={version} /> : <BuildFromSource />}
        <StatsLine />
      </div>
      <div className="shotbox">
        <img
          src={heroShot.src}
          width={heroShot.width}
          height={heroShot.height}
          alt="The ytdlpd Downloads page: a link field, filter chips and a numbered list of downloads, three of them in progress with amber progress lines."
          decoding="async"
          fetchPriority="high"
        />
        {moving.map((m) => (
          <i key={m.top} className="ov" aria-hidden style={{ top: m.top, '--from': m.from, '--dur': m.dur } as CSSProperties} />
        ))}
      </div>
    </section>
  );
} 