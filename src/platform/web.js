// One game per Wasm module. Only request a refresh while animating or after a wake-up.
let active;

export function context() {
    return document.createElement('canvas').getContext('webgl2', {
        antialias: false, depth: false, stencil: false,
    });
}

export function report(message) {
    window.dispatchEvent(new ErrorEvent('error', { message }));
    console.error(message);
}

export function wake() {
    active?.wake();
}

export function resize(width, height) {
    const style = active.canvas.style;
    style.aspectRatio = `${width} / ${height}`;
    style.width = `min(${width}px, 100%, ${100 * width / height}dvh)`;
}

export async function clipboard(copy, paste) {
    const app = active;
    // Leave the Rust frame before calling back, even when the clipboard API is absent.
    await Promise.resolve();
    if (copy != null) {
        try { await navigator.clipboard.writeText(copy); } catch { /* Permission denied. */ }
    }
    if (paste && active === app) {
        let text;
        try { text = await navigator.clipboard.readText(); } catch { /* Return None. */ }
        if (active === app) {
            app.game.pasted(text);
            wake();
        }
    }
}

export function launch(gl, game, title, width, height) {
    const canvas = gl.canvas;
    document.title = title;
    canvas.setAttribute('aria-label', title);
    canvas.style.touchAction = 'none';
    canvas.tabIndex = 0;
    const listeners = new AbortController();
    const on = (target, type, handler) => target.addEventListener(type, handler, { signal: listeners.signal });
    let pending, timer, scale, resized = true;
    function schedule() {
        clearTimeout(timer);
        pending ??= requestAnimationFrame(frame);
    }
    function stop() {
        active = undefined;
        cancelAnimationFrame(pending);
        clearTimeout(timer);
        observer.disconnect();
        listeners.abort();
        game.free();
    }
    // A draw can fail before the browser dispatches webglcontextlost.
    function failed(error) {
        stop();
        report(gl.isContextLost() ? 'WebGL context lost. Reload the page to restart.' : String(error));
    }
    function measure() {
        if (!resized && scale === devicePixelRatio) return;
        resized = false;
        const rect = canvas.getBoundingClientRect();
        const w = Math.max(1, Math.round(rect.width * devicePixelRatio));
        const h = Math.max(1, Math.round(rect.height * devicePixelRatio));
        if (canvas.width !== w || canvas.height !== h || scale !== devicePixelRatio) {
            scale = devicePixelRatio;
            canvas.width = w;
            canvas.height = h;
            game.resized(w, h, scale);
        }
    }
    function frame(now) {
        pending = undefined;
        try {
            measure();
            const delay = game.frame(now);
            if (delay == null) stop();
            else if (delay === 0) schedule();
            else if (isFinite(delay) && pending == null) {
                timer = setTimeout(schedule, Math.max(0, now + delay - performance.now()));
            }
        } catch (error) {
            failed(error);
        }
    }

    active = { canvas, game, wake: schedule };
    resize(width, height);
    document.body.append(canvas);
    const observer = new ResizeObserver(() => {
        resized = true;
        schedule();
    });
    observer.observe(canvas);
    on(window, 'resize', schedule);
    on(canvas, 'webglcontextlost', failed);
    on(document, 'visibilitychange', () => {
        game.visible(!document.hidden);
        // Animation callbacks stop in background tabs. Deliver suspension now.
        if (document.hidden) {
            cancelAnimationFrame(pending);
            clearTimeout(timer);
            frame(performance.now());
        } else schedule();
    });
    for (const type of ['blur', 'focus']) {
        on(window, type, () => { game.focused(document.hasFocus()); schedule(); });
    }
    game.focused(document.hasFocus());
    on(canvas, 'contextmenu', event => event.preventDefault());
    for (const type of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel', 'pointerleave']) {
        on(canvas, type, event => {
            if (type === 'pointerdown') canvas.setPointerCapture(event.pointerId);
            const touch = event.pointerType === 'mouse' ? undefined : event.pointerId;
            game.pointer(type, touch, event.buttons, event.offsetX, event.offsetY);
            schedule();
        });
    }
    on(canvas, 'wheel', event => {
        event.preventDefault();
        const unit = [1, 16, canvas.clientHeight][event.deltaMode];
        game.scroll(event.offsetX, event.offsetY, event.deltaX * unit, event.deltaY * unit);
        schedule();
    });
    for (const type of ['keydown', 'keyup']) {
        on(window, type, event => {
            const down = type === 'keydown';
            const code = event.code.replace(/^(Key|Arrow)/, '').replace(/^Numpad/, 'Pad')
                .replace(/^Bracket(Left|Right)$/, '$1Bracket').replace(/^Meta/, 'Logo')
                .replace(/^(Shift|Control|Alt|Logo)(Left|Right)$/, '$2$1');
            const modifiers = event.shiftKey | event.ctrlKey << 1 | event.altKey << 2 | event.metaKey << 3;
            const typing = down && !event.metaKey && (!event.ctrlKey || event.altKey) && [...event.key].length === 1;
            game.key(code, down, event.repeat, modifiers, typing ? event.key : '');
            if (code === 'Space' || event.code.startsWith('Arrow')) event.preventDefault();
            schedule();
        });
    }
    schedule();
}
