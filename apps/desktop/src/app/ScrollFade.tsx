import { type HTMLAttributes, useCallback, useEffect, useRef, useState } from "react";

/**
 * A scrolling region that fades its top and bottom edge while there is more to scroll that way (the
 * `.fogon-scroll-fade` mask in styles.css), so a list cut by a fixed header or footer reads as continuing.
 */
export function ScrollFade({ className, children, ...props }: HTMLAttributes<HTMLDivElement>) {
  const ref = useRef<HTMLDivElement>(null);
  const [edges, setEdges] = useState({ top: false, bottom: false });

  const measure = useCallback(() => {
    const element = ref.current;
    if (element === null) {
      return;
    }
    const top = element.scrollTop > 0;
    // One pixel of slack: fractional zoom leaves the last scroll position a hair short of the end.
    const bottom = element.scrollTop + element.clientHeight < element.scrollHeight - 1;
    setEdges((was) => (was.top === top && was.bottom === bottom ? was : { top, bottom }));
  }, []);

  useEffect(() => {
    const element = ref.current;
    measure();
    if (element === null || typeof ResizeObserver === "undefined") {
      return;
    }
    // The region and its content both change size: the window, the sidebar's width, a project added.
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    for (const child of Array.from(element.children)) {
      observer.observe(child);
    }
    return () => observer.disconnect();
  }, [measure]);

  return (
    <div
      ref={ref}
      onScroll={measure}
      data-fade-top={edges.top}
      data-fade-bottom={edges.bottom}
      className={`fogon-scroll-fade overflow-y-auto ${className ?? ""}`}
      {...props}
    >
      {children}
    </div>
  );
}
