import { CatchBoundary } from '@tanstack/react-router';
import Link from 'fumadocs-core/link';
import { ShelfScene } from '@/components/shelf-scene';

const facts = [
  ['Let go at the top', 'Your default format'],
  ['Let go on a line', 'That format, its size shown before'],
  ['Several links in a marked text', 'All of them at once'],
  ['Wrong link', 'Undo, for 3 seconds'],
  ['Copied links', 'A small tab offers them, if you switch that on'],
];

export function DropShelf() {
  return (
    <section className="wrap block shelf" id="drop-shelf">
      <div>
        <h2>Drag a link to the corner</h2>
        <p className="sub">
          The drop shelf comes out at the corner you chose. It reads the page while you hold the link, and takes it in the format
          you let go on.
        </p>
      </div>
      <div className="shelf-scene">
        {/* Decoration: if it breaks, the words stay. */}
        <CatchBoundary getResetKey={() => 'shelf'} errorComponent={() => null}>
          <ShelfScene />
        </CatchBoundary>
      </div>
      <div>
        <dl>
          {facts.map(([when, what]) => (
            <div key={when}>
              <dt>{when}</dt>
              <dd>{what}</dd>
            </div>
          ))}
        </dl>
        <p className="quiet">
          Windows only. Off until you switch it on in Settings, Drop shelf.{' '}
          <Link className="link" href="/docs/downloading#drop-shelf">
            How it works
          </Link>
        </p>
      </div>
    </section>
  );
}
