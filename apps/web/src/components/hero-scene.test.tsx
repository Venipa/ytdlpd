import { expect, test } from 'bun:test';
import { renderToStaticMarkup } from 'react-dom/server';
import { frameAt, HeroScene, LENGTH } from './hero-scene';

const html = (time: number) => renderToStaticMarkup(frameAt(time).view);

test('goes from the copied link to the named file, one step after the other', () => {
  const steps: number[] = [];
  for (let time = 0; time < LENGTH; time += 50) {
    const frame = frameAt(time);
    if (steps.at(-1) !== frame.step) steps.push(frame.step);
    expect(frame.done).toBeGreaterThan(0);
    expect(frame.done).toBeLessThanOrEqual(1);
    expect(renderToStaticMarkup(frame.view)).not.toContain('100%');
  }
  expect(steps).toEqual([0, 1, 2, 3, 4]);
  expect(html(0)).toContain('https://videos.example/watch?v=a1b2c3');
});

test('rests on the finished download with its file name', () => {
  const last = html(LENGTH - 1);
  expect(last).toContain('Harbour walk, part 1 [a1b2c3].mp4');
  expect(last).not.toContain('Downloading');
});

test('the static page has the description, every step and the pause button', () => {
  const page = renderToStaticMarkup(<HeroScene />);
  expect(page.match(/aria-current="step"/g)).toHaveLength(1);
  for (const text of ['Copy a link', 'Add it', 'Pick a preset', 'It downloads', 'A named file', 'Pause', 'Animation:']) expect(page).toContain(text);
});
