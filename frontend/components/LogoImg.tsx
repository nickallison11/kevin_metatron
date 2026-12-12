"use client";

import { type CSSProperties, useEffect, useState } from "react";

type Tone = "dark" | "light" | null;
type Shape = { tone: Tone; ratio: number };

/** Width ÷ height above which a logo counts as landscape (a wordmark). */
export const WIDE_RATIO = 1.4;
/** Widest a landscape logo is shown in a header, as a multiple of its height. */
const MAX_HEADER_RATIO = 3;

// One analysis per image for the whole page session.
const shapes = new Map<string, Shape>();
const waiting = new Map<string, Promise<Shape>>();

/**
 * Looks at a logo once: its width ÷ height, whether it's partly transparent,
 * and whether its visible pixels are dark or light. Opaque logos (their own
 * background) get tone null.
 */
function analyse(src: string): Promise<Shape> {
  const known = shapes.get(src);
  if (known) return Promise.resolve(known);
  const pending = waiting.get(src);
  if (pending) return pending;
  const p = new Promise<Shape>((resolve) => {
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => {
      const ratio = img.naturalWidth && img.naturalHeight ? img.naturalWidth / img.naturalHeight : 1;
      let tone: Tone = null;
      try {
        const n = 48;
        const c = document.createElement("canvas");
        c.width = n;
        c.height = n;
        const ctx = c.getContext("2d");
        if (ctx) {
          ctx.drawImage(img, 0, 0, n, n);
          const px = ctx.getImageData(0, 0, n, n).data;
          let clear = 0;
          let seen = 0;
          let lum = 0;
          for (let i = 0; i < px.length; i += 4) {
            const a = px[i + 3];
            if (a < 200) clear++;
            if (a > 40) {
              seen++;
              lum += (0.2126 * px[i] + 0.7152 * px[i + 1] + 0.0722 * px[i + 2]) / 255;
            }
          }
          if (clear / (n * n) > 0.08 && seen > 0) {
            const avg = lum / seen;
            tone = avg < 0.45 ? "dark" : avg > 0.7 ? "light" : null;
          }
        }
      } catch {
        tone = null; // the image can't be read (no CORS): show it as it is
      }
      const shape = { tone, ratio };
      shapes.set(src, shape);
      resolve(shape);
    };
    img.onerror = () => {
      const shape = { tone: null, ratio: 1 };
      shapes.set(src, shape);
      resolve(shape);
    };
    img.src = src;
  });
  waiting.set(src, p);
  return p;
}

/** Width ÷ height of a logo, once known (1 until then). */
export function useLogoRatio(src: string | null | undefined): number {
  const [ratio, setRatio] = useState(src ? (shapes.get(src)?.ratio ?? 1) : 1);
  useEffect(() => {
    if (!src) {
      setRatio(1);
      return;
    }
    let live = true;
    void analyse(src).then((s) => live && setRatio(s.ratio));
    return () => {
      live = false;
    };
  }, [src]);
  return ratio;
}

function useLightTheme(): boolean {
  const [light, setLight] = useState(false);
  useEffect(() => {
    const el = document.documentElement;
    const read = () => setLight(el.classList.contains("light"));
    read();
    const mo = new MutationObserver(read);
    mo.observe(el, { attributes: true, attributeFilter: ["class"] });
    return () => mo.disconnect();
  }, []);
  return light;
}

/**
 * A logo image.
 * - A transparent logo that would disappear on the current theme (dark logo in
 *   dark mode, light logo in light mode) gets a contrasting background.
 * - In a square tile, a landscape logo gets some padding so it isn't jammed
 *   against the edges.
 * - With `wideHeight` (page headers), a landscape logo keeps its shape: the
 *   tile is that tall and up to 3× as wide.
 */
export function LogoImg({
  src,
  alt = "",
  className,
  style,
  wideHeight,
  onError,
}: {
  src: string;
  alt?: string;
  className?: string;
  style?: CSSProperties;
  wideHeight?: number;
  onError?: () => void;
}) {
  const [shape, setShape] = useState<Shape>(shapes.get(src) ?? { tone: null, ratio: 1 });
  const [box, setBox] = useState(0);
  const light = useLightTheme();
  useEffect(() => {
    let live = true;
    void analyse(src).then((s) => live && setShape(s));
    return () => {
      live = false;
    };
  }, [src]);
  const backed = (shape.tone === "dark" && !light) || (shape.tone === "light" && light);
  const wide = shape.ratio > WIDE_RATIO;
  const s: CSSProperties = { ...style };
  if (backed) s.background = "var(--text)";
  if (wide && wideHeight) {
    s.height = wideHeight;
    s.width = Math.round(wideHeight * Math.min(shape.ratio, MAX_HEADER_RATIO));
    s.padding = Math.round(wideHeight * 0.12);
  } else if (wide && box) {
    s.padding = Math.round(box * 0.12);
  }
  return (
    // eslint-disable-next-line @next/next/no-img-element
    <img
      src={src}
      alt={alt}
      // Same CORS mode as the analysis, so both use one cached copy and the
      // canvas can read it.
      crossOrigin="anonymous"
      onError={onError}
      onLoad={(e) => setBox(e.currentTarget.clientWidth)}
      className={className}
      style={s}
    />
  );
}
