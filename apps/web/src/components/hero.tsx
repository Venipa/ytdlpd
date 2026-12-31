import { CatchBoundary } from '@tanstack/react-router';
import Link from 'fumadocs-core/link';
import { DownloadButton } from '@/components/download';
import { HeroScene } from '@/components/hero-scene';
import { formatDate, num, stats } from '@/lib/stats';

const latest = stats.latest;
const version = latest?.tag.replace(/^v/, '') ?? '';
const plural = (n: number, one: string) => `${num(n)} ${one}${n === 1 ? '' : 's'}`;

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
    <section className="hero">
      <div className="wrap hero-words">
        <h1>
          Every download,
          <br /> kept in order.
        </h1>
        <div>
          <p className="lede">
            Paste a link, pick a preset, get a correctly named file. A native desktop app for anything yt-dlp
            supports, on Windows, macOS and Linux.
          </p>
          {latest?.assets.length ? <DownloadButton assets={latest.assets} version={version} /> : <BuildFromSource />}
          <StatsLine />
        </div>
      </div>
      {/* Decoration: if it breaks, the headline and the download button stay. */}
      <CatchBoundary getResetKey={() => 'scene'} errorComponent={() => null}>
        <HeroScene />
      </CatchBoundary>
    </section>
  );
}
