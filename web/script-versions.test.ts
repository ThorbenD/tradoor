import { assertEquals } from 'jsr:@std/assert';
import { versioned } from './script-versions.ts';

const hashes: Record<string, string> = { 'doc.js': 'abc123', 'moved.js': 'def456' };
const hashOf = (name: string) => hashes[name] ?? null;

Deno.test('a page names each script it keeps with its content hash', () => {
  assertEquals(
    versioned('<script src="/moved.js" defer></script><script src="/doc.js"></script>', hashOf),
    '<script src="/moved.js?v=def456" defer></script><script src="/doc.js?v=abc123"></script>',
  );
});

Deno.test('a script that is not there, or built with a hashed name, is left alone', () => {
  const html = '<script src="/gone.js"></script><script type="module" src="/assets/index-Ab12.js"></script>';
  assertEquals(versioned(html, hashOf), html);
});
