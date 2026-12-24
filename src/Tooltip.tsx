import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';

const delayMs = 500;

export function TooltipLayer() {
  const [target, setTarget] = useState<HTMLElement | null>(null);
  const bubble = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    let timer = 0, hovered: HTMLElement | null = null;
    const show = (element: HTMLElement | null) => {
      if (element === hovered) return;
      hovered = element;
      window.clearTimeout(timer);
      setTarget(null);
      if (element) timer = window.setTimeout(() => { if (element.isConnected) setTarget(element); }, delayMs);
    };
    const find = (node: EventTarget | null) => node instanceof Element ? node.closest<HTMLElement>('[data-tooltip]') : null;
    const over = (event: Event) => show(find(event.target));
    const focus = (event: Event) => { if (event.target instanceof Element && event.target.matches(':focus-visible')) show(find(event.target)); };
    const close = () => { window.clearTimeout(timer); hovered = null; setTarget(null); };
    const events = [['pointerover', over], ['focusin', focus], ['focusout', close], ['pointerdown', close], ['keydown', close]] as const;
    for (const [name, listener] of events) document.addEventListener(name, listener, true);
    window.addEventListener('scroll', close, true);
    window.addEventListener('resize', close);
    return () => {
      window.clearTimeout(timer);
      for (const [name, listener] of events) document.removeEventListener(name, listener, true);
      window.removeEventListener('scroll', close, true);
      window.removeEventListener('resize', close);
    };
  }, []);
  useLayoutEffect(() => {
    const element = bubble.current;
    if (!target || !element) return;
    element.showPopover();
    const bounds = target.getBoundingClientRect(), size = element.getBoundingClientRect();
    element.style.left = `${Math.max(8, Math.min(bounds.left + (bounds.width - size.width) / 2, innerWidth - size.width - 8))}px`;
    element.style.top = `${bounds.bottom + size.height + 8 < innerHeight ? bounds.bottom + 8 : Math.max(8, bounds.top - size.height - 8)}px`;
    const observer = new MutationObserver(() => { if (!target.isConnected || !target.getClientRects().length) setTarget(null); });
    observer.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['hidden', 'open'] });
    return () => observer.disconnect();
  }, [target]);
  return target?.dataset.tooltip ? createPortal(<span ref={bubble} popover="manual" role="tooltip" className="action-tooltip">{target.dataset.tooltip}</span>, document.body) : null;
}
