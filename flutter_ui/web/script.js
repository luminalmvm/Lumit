globalThis.lumitScript = {
  run(source, lumit, ae, scriptui, commands, args, path, ask) {
    const frame = document.createElement('iframe');
    frame.hidden = true;
    document.body.append(frame);
    const page = frame.contentWindow;
    const asked = (kind, a, b) => {
      const said = ask(kind, String(a), b === undefined ? '' : String(b));
      if (said[0] === '=') return said.slice(1);
      const wrong = JSON.parse(said.slice(1));
      const error = new page.Error(wrong.message);
      error.code = wrong.code;
      throw error;
    };
    const N = {
      log: (line) => { asked('log', line); },
      rateOf: (fps) => asked('rateOf', Number(fps)),
      frameOn: (seconds, num, den) =>
        Number(asked('frameOn', Number(seconds), JSON.stringify([num, den]))),
    };
    for (const kind of ['call', 'read', 'chooseFile', 'readText', 'exists', 'list', 'mayWrite',
      'writeText', 'appendText', 'makeFolder', 'removeFile', 'alert', 'dialog', 'nameStep',
      'newKey']) {
      N[kind] = (a, b) => asked(kind, a, b);
    }
    try {
      page.eval(lumit)(N, page.JSON.parse(commands), page.JSON.parse(args));
      page.eval(ae)(N, path, false);
      page.eval(scriptui)(N);
      const value = page.eval(source);
      if (typeof N.finish === 'function') N.finish();
      let text;
      try {
        text = page.JSON.stringify(value);
      } catch (_) {}
      return JSON.stringify({ ok: true, value: text });
    } catch (e) {
      if (e instanceof page.Error || e instanceof Error) {
        return JSON.stringify({
          error: true,
          message: String(e.message),
          name: String(e.name),
          stack: String(e.stack || ''),
        });
      }
      let message;
      try {
        message = String(e);
      } catch (_) {
        message = typeof e;
      }
      return JSON.stringify({ message });
    } finally {
      frame.remove();
    }
  },
};
