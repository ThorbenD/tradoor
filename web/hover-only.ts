/**
 * A rule with `:hover` in it, only where something hovers: on a phone a tap is a hover that stays, so a button
 * pressed kept its hover look until the next tap elsewhere. A rule with other selectors beside the hover ones
 * keeps those as they were. Rules already inside a hover media query are left alone.
 */
// The few PostCSS shapes used here: postcss comes with Vite, not as a package of ours.
interface Node { type: string; parent?: Node; name?: string; params?: string }
interface Rule extends Node { selector: string; selectors: string[]; clone(o: { selectors: string[] }): Rule; replaceWith(n: Node): void; after(n: Node): void }
interface Media extends Node { append(n: Node): void }
type Plugin = { postcssPlugin: string; Rule(rule: Rule, helpers: { AtRule: new (o: { name: string; params: string }) => Media }): void };

const WITHIN = /\bhover\b/;

export const hoverOnly = (): Plugin => ({
  postcssPlugin: 'tradoor-hover-only',
  Rule(rule: Rule, { AtRule }) {
    if (!rule.selector.includes(':hover')) return;
    for (let p = rule.parent; p; p = p.parent) if (p.type === 'atrule' && (p.name === 'keyframes' || WITHIN.test(p.params ?? ''))) return;
    const hover = rule.selectors.filter((s) => s.includes(':hover'));
    const rest = rule.selectors.filter((s) => !s.includes(':hover'));
    const media = new AtRule({ name: 'media', params: '(hover: hover)' });
    if (!rest.length) {
      rule.replaceWith(media);
      media.append(rule);
      return;
    }
    media.append(rule.clone({ selectors: hover }));
    rule.selectors = rest;
    rule.after(media);
  },
});
