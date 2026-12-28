/* @ds-bundle: {"format":4,"namespace":"Kite","components":[{"name":"Icon"},{"name":"Button"},{"name":"Kbd"},{"name":"Avatar"},{"name":"LabelChip"},{"name":"SidebarItem"},{"name":"MessageRow"},{"name":"MessageCard"},{"name":"AttachmentItem"},{"name":"AttachmentRail"},{"name":"ThreadView"},{"name":"CommandPalette"},{"name":"Toast"}]} */
(function () {
  var React = window.React;
  var h = React.createElement;
  var useState = React.useState, useRef = React.useRef, useMemo = React.useMemo;

  function cx() { return Array.prototype.filter.call(arguments, Boolean).join(' '); }
  var TONES = ['lilac', 'sky', 'mint', 'butter', 'rose', 'peach'];
  function toneFor(name) {
    var s = 0, str = String(name || '');
    for (var i = 0; i < str.length; i++) s = (s * 31 + str.charCodeAt(i)) >>> 0;
    return TONES[s % TONES.length];
  }

  // Stand-in stroke glyphs for previews. The Mac app uses SF Symbols (see README, Iconography).
  var PATHS = {
    inbox: 'M3 13h4l2 3h6l2-3h4M5 5h14l2 8v6H3v-6z',
    star: 'M12 3.5l2.6 5.3 5.9.9-4.25 4.1 1 5.8L12 16.9l-5.25 2.7 1-5.8L3.5 9.7l5.9-.9z',
    send: 'M4 12l16-8-6 16-2.5-6.5z',
    draft: 'M5 19h4l10-10-4-4L5 15z',
    archive: 'M3 5h18v4H3zM5 9v10h14V9M10 13h4',
    trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13',
    clip: 'M20 11.5l-7.8 7.8a5 5 0 0 1-7.1-7.1L13 4.3a3.4 3.4 0 0 1 4.8 4.8l-7.9 7.9a1.7 1.7 0 0 1-2.4-2.4l7.3-7.3',
    search: 'M11 4a7 7 0 1 1 0 14 7 7 0 0 1 0-14zM16 16l4.5 4.5',
    download: 'M12 4v11M7 10l5 5 5-5M5 20h14',
    eye: 'M2.5 12s3.5-6.5 9.5-6.5 9.5 6.5 9.5 6.5-3.5 6.5-9.5 6.5S2.5 12 2.5 12zM12 9.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5z',
    jump: 'M7 17L17 7M9 7h8v8',
    reply: 'M10 7L5 12l5 5M5 12h9a5 5 0 0 1 5 5v1',
    forward: 'M14 7l5 5-5 5M19 12h-9a5 5 0 0 0-5 5v1',
    tag: 'M3 12V4h8l10 10-8 8zM7.5 7.5h.01',
    clock: 'M12 3a9 9 0 1 1 0 18 9 9 0 0 1 0-18zM12 7v5l3 2',
    compose: 'M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z',
    chevron: 'M9 6l6 6-6 6',
    sort: 'M7 4v16M3 16l4 4 4-4M17 20V4M13 8l4-4 4 4'
  };

  function Icon(p) {
    var size = p.size || 16;
    return h('svg', {
      className: cx('k-icon', p.className), width: size, height: size, viewBox: '0 0 24 24',
      fill: p.filled ? 'currentColor' : 'none', stroke: 'currentColor', strokeWidth: 1.75,
      strokeLinecap: 'round', strokeLinejoin: 'round', 'aria-hidden': true
    }, h('path', { d: PATHS[p.name] || PATHS.chevron }));
  }

  function Kbd(p) {
    var keys = p.keys || (Array.isArray(p.children) ? p.children : [p.children]);
    return h('span', { className: cx('k-kbd-group', p.className), 'aria-label': p.label },
      keys.map(function (k, i) { return h('kbd', { key: i, className: 'k-kbd' }, k); }));
  }

  function Button(p) {
    var variant = p.variant || 'quiet', size = p.size || 'md';
    var rest = Object.assign({}, p);
    ['variant', 'size', 'icon', 'shortcut', 'className', 'children'].forEach(function (k) { delete rest[k]; });
    var sc = p.shortcut ? (Array.isArray(p.shortcut) ? p.shortcut : [p.shortcut]) : null;
    return h('button', Object.assign({ type: 'button' }, rest, {
      className: cx('k-btn', 'k-btn-' + variant, size === 'sm' && 'k-btn-sm', !p.children && 'k-btn-icon', p.className),
      title: rest.title || (sc ? (typeof p.children === 'string' ? p.children + ' · ' : '') + sc.join(' ') : undefined)
    }), p.icon ? h(Icon, { name: p.icon, size: size === 'sm' ? 14 : 16 }) : null,
      p.children ? h('span', null, p.children) : null,
      sc && p.children ? h(Kbd, { keys: sc }) : null);
  }

  function Avatar(p) {
    var size = p.size || 28;
    var initials = (p.name || '?').split(/\s+/).map(function (w) { return w[0]; }).slice(0, 2).join('').toUpperCase();
    return h('span', {
      className: cx('k-avatar', 'k-tone-' + (p.tone || toneFor(p.name)), p.className),
      style: { width: size, height: size, fontSize: Math.max(9, Math.round(size * 0.4)) }, title: p.name
    }, initials);
  }

  function LabelChip(p) {
    return h('span', { className: cx('k-chip', 'k-tone-' + (p.tone || 'lilac'), p.className) }, p.children);
  }

  function SidebarItem(p) {
    return h('div', {
      className: cx('k-side-item', p.active && 'is-active'), role: 'button', tabIndex: 0, onClick: p.onClick
    },
      p.tone ? h('span', { className: cx('k-side-dot', 'k-dot-' + p.tone) }) : h(Icon, { name: p.icon || 'inbox', size: 16 }),
      h('span', { className: 'k-side-label' }, p.label),
      p.shortcut ? h(Kbd, { keys: Array.isArray(p.shortcut) ? p.shortcut : [p.shortcut], className: 'k-side-kbd' }) : null,
      p.count ? h('span', { className: 'k-side-count' }, p.count) : null);
  }

  function MessageRow(p) {
    return h('div', {
      className: cx('k-msg', p.unread && 'is-unread', p.cursor && 'is-cursor', p.checked && 'is-checked'),
      role: 'row', 'aria-selected': !!p.cursor, onClick: p.onClick
    },
      h('span', { className: 'k-msg-dot', 'aria-label': p.unread ? 'Unread' : undefined }),
      h(Avatar, { name: p.sender, tone: p.tone, size: 28 }),
      h('div', { className: 'k-msg-main' },
        h('div', { className: 'k-msg-line' },
          h('span', { className: 'k-msg-sender' }, p.sender),
          p.count > 1 ? h('span', { className: 'k-msg-count' }, p.count) : null),
        h('div', { className: 'k-msg-line' },
          h('span', { className: 'k-msg-sub' }, p.subject, p.snippet ? h('span', { className: 'k-msg-snip' }, ' — ' + p.snippet) : null),
          (p.labels || []).map(function (l, i) { return h(LabelChip, { key: i, tone: l.tone }, l.name); }))),
      h('div', { className: 'k-msg-meta' },
        h('span', null, p.time),
        h('span', { className: 'k-msg-flags' },
          p.attachments ? h('span', { className: 'k-msg-att', title: p.attachments + ' attachments' }, h(Icon, { name: 'clip', size: 12 }), p.attachments) : null,
          p.starred ? h('span', { className: 'k-star' }, h(Icon, { name: 'star', size: 12, filled: true })) : null)));
  }

  var EXT = { pdf: 'rose', image: 'sky', doc: 'lilac', sheet: 'mint', slides: 'peach', zip: 'butter', other: 'butter' };
  function extOf(name) { var m = /\.([a-z0-9]+)$/i.exec(name || ''); return m ? m[1].slice(0, 4) : 'file'; }

  function FilePill(p) {
    return h('button', { type: 'button', className: 'k-file-pill', onClick: p.onClick },
      h('span', { className: cx('k-file-dot', 'k-dot-' + (EXT[p.type] || 'butter')) }),
      h('span', { className: 'k-file-pill-name' }, p.name),
      h('span', { className: 'k-file-pill-size' }, p.size));
  }

  function MessageCard(p) {
    var tone = p.tone || toneFor(p.sender);
    if (p.collapsed) {
      return h('div', { id: p.id ? 'k-msg-' + p.id : undefined, className: cx('k-card', 'is-collapsed', p.flash && 'is-flash'), onClick: p.onToggle, role: 'button', tabIndex: 0 },
        h('div', { className: 'k-card-head' },
          h(Avatar, { name: p.sender, tone: tone, size: 24 }),
          h('span', { className: 'k-card-from' }, p.sender),
          h('span', { className: 'k-card-snip' }, p.snippet || p.body),
          p.attachments && p.attachments.length ? h('span', { className: 'k-card-att' }, h(Icon, { name: 'clip', size: 12 }), p.attachments.length) : null,
          h('span', { className: 'k-card-time' }, p.time)));
    }
    var paras = String(p.body || '').split(/\n\n+/);
    return h('div', { id: p.id ? 'k-msg-' + p.id : undefined, className: cx('k-card', p.flash && 'is-flash') },
      h('div', { className: 'k-card-head', onClick: p.onToggle },
        h(Avatar, { name: p.sender, tone: tone, size: 28 }),
        h('div', { className: 'k-card-who' },
          h('span', { className: 'k-card-from' }, p.sender),
          h('span', { className: 'k-card-to' }, 'to ' + (p.to || 'me'))),
        h('span', { className: 'k-card-time' }, p.time)),
      h('div', { className: 'k-card-body' }, paras.map(function (t, i) { return h('p', { key: i }, t); })),
      p.attachments && p.attachments.length ? h('div', { className: 'k-card-files' },
        p.attachments.map(function (a) { return h(FilePill, Object.assign({ key: a.id }, a, { onClick: function () { p.onAttachment && p.onAttachment(a); } })); })) : null);
  }

  function AttachmentItem(p) {
    var tone = EXT[p.type] || 'butter';
    return h('div', {
      className: cx('k-att', p.active && 'is-active'), role: 'option', 'aria-selected': !!p.active, title: p.name + ' · ' + p.sender + ' · ' + (p.time || p.date),
      onClick: p.onClick, onDoubleClick: p.onJump
    },
      h('span', { className: cx('k-att-tile', 'k-tone-' + tone) }, extOf(p.name)),
      h('div', { className: 'k-att-main' },
        h('div', { className: 'k-att-name' }, h('span', { className: 'k-att-name-text' }, p.name),
          p.version ? h('span', { className: 'k-att-ver', title: 'Newer version of a file sent earlier in this thread' }, 'v' + p.version) : null),
        h('div', { className: 'k-att-meta' },
          h('span', { className: cx('k-file-dot', 'k-dot-' + (p.senderTone || toneFor(p.sender))) }),
          h('span', { className: 'k-att-sender' }, p.sender),
          h('span', null, '·'),
          h('span', { className: 'k-att-date' }, p.date))),
      h('span', { className: 'k-att-size' }, p.size),
      h('span', { className: 'k-att-actions' },
        h('button', { type: 'button', className: 'k-icon-btn', title: 'Quick Look · Space', onClick: function (e) { e.stopPropagation(); p.onPreview && p.onPreview(); } }, h(Icon, { name: 'eye', size: 14 })),
        h('button', { type: 'button', className: 'k-icon-btn', title: 'Jump to message · Return', onClick: function (e) { e.stopPropagation(); p.onJump && p.onJump(); } }, h(Icon, { name: 'jump', size: 14 })),
        h('button', { type: 'button', className: 'k-icon-btn', title: 'Save to Downloads · ⌘S', onClick: function (e) { e.stopPropagation(); } }, h(Icon, { name: 'download', size: 14 }))));
  }

  var FILTERS = [
    { id: 'all', label: 'All', test: function () { return true; } },
    { id: 'images', label: 'Images', test: function (a) { return a.type === 'image'; } },
    { id: 'docs', label: 'Docs', test: function (a) { return a.type === 'pdf' || a.type === 'doc' || a.type === 'sheet' || a.type === 'slides'; } },
    { id: 'other', label: 'Other', test: function (a) { return a.type === 'zip' || a.type === 'other'; } }
  ];

  function AttachmentRail(p) {
    var all = p.attachments || [];
    var fs = useState('all'), filter = fs[0], setFilter = fs[1];
    var os = useState(p.order || 'newest'), order = os[0], setOrder = os[1];
    var as = useState(p.activeId || null), activeId = as[0], setActive = as[1];
    var listRef = useRef(null);
    var f = FILTERS.filter(function (x) { return x.id === filter; })[0];
    var shown = useMemo(function () {
      var xs = all.filter(f.test);
      return order === 'newest' ? xs.slice().reverse() : xs;
    }, [all, filter, order]);
    var groups = [];
    shown.forEach(function (a) {
      var g = groups[groups.length - 1];
      if (!g || g.day !== a.day) groups.push(g = { day: a.day, items: [] });
      g.items.push(a);
    });
    function jump(a) { setActive(a.id); p.onJump && p.onJump(a); }
    function onKey(e) {
      var i = shown.findIndex(function (a) { return a.id === activeId; });
      if (e.key === 'j' || e.key === 'ArrowDown') { e.preventDefault(); var n = shown[Math.min(shown.length - 1, i + 1)]; n && setActive(n.id); }
      else if (e.key === 'k' || e.key === 'ArrowUp') { e.preventDefault(); var q = shown[Math.max(0, i - 1)]; q && setActive(q.id); }
      else if (e.key === 'Enter' && i >= 0) { e.preventDefault(); jump(shown[i]); }
      else if (e.key === ' ' && i >= 0) { e.preventDefault(); p.onPreview && p.onPreview(shown[i]); }
    }
    return h('aside', { className: cx('k-rail', p.className), 'aria-label': 'Attachments in this conversation' },
      h('div', { className: 'k-rail-head' },
        h(Icon, { name: 'clip', size: 14 }),
        h('span', { className: 'k-rail-title' }, 'Attachments'),
        h('span', { className: 'k-rail-count' }, all.length),
        h('button', {
          type: 'button', className: 'k-rail-sort', onClick: function () { setOrder(order === 'newest' ? 'oldest' : 'newest'); },
          title: 'Toggle order'
        }, h(Icon, { name: 'sort', size: 12 }), order === 'newest' ? 'Newest' : 'Oldest')),
      h('div', { className: 'k-seg', role: 'tablist' }, FILTERS.map(function (x) {
        var n = all.filter(x.test).length;
        return h('button', { key: x.id, type: 'button', role: 'tab', 'aria-selected': filter === x.id, className: cx(filter === x.id && 'is-on'), disabled: !n && x.id !== 'all', onClick: function () { setFilter(x.id); } },
          x.label, h('span', { className: 'k-seg-n' }, n));
      })),
      h('div', { className: 'k-rail-list', ref: listRef, tabIndex: 0, role: 'listbox', onKeyDown: onKey },
        groups.length ? groups.map(function (g) {
          return h('div', { key: g.day, className: 'k-rail-group' },
            h('div', { className: 'k-rail-day' }, g.day),
            g.items.map(function (a) {
              return h(AttachmentItem, Object.assign({ key: a.id }, a, {
                active: a.id === activeId,
                onClick: function () { setActive(a.id); },
                onJump: function () { jump(a); },
                onPreview: function () { p.onPreview && p.onPreview(a); }
              }));
            }));
        }) : h('div', { className: 'k-rail-empty' }, 'No ' + f.label.toLowerCase() + ' in this conversation')),
      h('div', { className: 'k-rail-foot' },
        h('span', null, h(Kbd, { keys: ['⇧', 'A'] }), ' focus'),
        h('span', null, h(Kbd, { keys: ['J', 'K'] }), ' move'),
        h('span', null, h(Kbd, { keys: ['Space'] }), ' preview'),
        h('span', null, h(Kbd, { keys: ['↵'] }), ' jump')));
  }

  function ThreadView(p) {
    var msgs = p.messages || [];
    var es = useState(function () {
      var o = {}; msgs.forEach(function (m, i) { o[m.id] = !(m.expanded || i === msgs.length - 1); }); return o;
    }), collapsed = es[0], setCollapsed = es[1];
    var fl = useState(null), flash = fl[0], setFlash = fl[1];
    var atts = [];
    msgs.forEach(function (m) {
      (m.attachments || []).forEach(function (a) {
        atts.push(Object.assign({ sender: m.sender, senderTone: m.tone, date: String(m.time).split(',')[0], time: m.time, day: m.day, messageId: m.id }, a));
      });
    });
    function jump(a) {
      setCollapsed(function (c) { var n = Object.assign({}, c); n[a.messageId] = false; return n; });
      setFlash(a.messageId);
      setTimeout(function () {
        var el = document.getElementById('k-msg-' + a.messageId);
        if (el) el.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
      }, 0);
      setTimeout(function () { setFlash(null); }, 900);
    }
    return h('div', { className: 'k-thread', style: p.height ? { height: p.height } : null },
      h('div', { className: 'k-thread-reader' },
        h('div', { className: 'k-thread-bar' },
          h(Button, { variant: 'ghost', size: 'sm', icon: 'archive', shortcut: 'E', title: 'Archive · E' }),
          h(Button, { variant: 'ghost', size: 'sm', icon: 'trash', title: 'Delete · #' }),
          h(Button, { variant: 'ghost', size: 'sm', icon: 'tag', title: 'Label · L' }),
          h(Button, { variant: 'ghost', size: 'sm', icon: 'clock', title: 'Snooze · B' }),
          h('span', { className: 'k-grow' }),
          h(Button, { variant: 'quiet', size: 'sm', icon: 'reply', shortcut: 'R' }, 'Reply'),
          h(Button, { variant: 'quiet', size: 'sm', icon: 'forward', shortcut: 'F' }, 'Forward')),
        h('h1', { className: 'k-thread-subject' }, p.subject),
        h('div', { className: 'k-thread-labels' },
          (p.labels || []).map(function (l, i) { return h(LabelChip, { key: i, tone: l.tone }, l.name); }),
          h('span', { className: 'k-thread-n' }, msgs.length + ' messages · ' + atts.length + ' attachments')),
        h('div', { className: 'k-thread-msgs' }, msgs.map(function (m) {
          return h(MessageCard, Object.assign({ key: m.id }, m, {
            collapsed: collapsed[m.id], flash: flash === m.id,
            onToggle: function () { setCollapsed(function (c) { var n = Object.assign({}, c); n[m.id] = !c[m.id]; return n; }); },
            attachments: (m.attachments || []).map(function (a) { return Object.assign({ messageId: m.id }, a); })
          }));
        }))),
      h(AttachmentRail, { attachments: atts, onJump: jump, activeId: p.activeAttachment }));
  }

  function CommandPalette(p) {
    var qs = useState(p.query || ''), q = qs[0], setQ = qs[1];
    var is = useState(0), idx = is[0], setIdx = is[1];
    var items = (p.items || []).filter(function (it) { return !q || it.label.toLowerCase().indexOf(q.toLowerCase()) >= 0; });
    function onKey(e) {
      if (e.key === 'ArrowDown') { e.preventDefault(); setIdx(Math.min(items.length - 1, idx + 1)); }
      if (e.key === 'ArrowUp') { e.preventDefault(); setIdx(Math.max(0, idx - 1)); }
    }
    var last = null;
    return h('div', { className: 'k-pal', role: 'dialog', 'aria-label': 'Command palette' },
      h('div', { className: 'k-pal-input' },
        h(Icon, { name: 'search', size: 16 }),
        h('input', { value: q, placeholder: p.placeholder || 'Search mail, jump to a label, or run a command', onChange: function (e) { setQ(e.target.value); setIdx(0); }, onKeyDown: onKey, 'aria-label': 'Command' }),
        h(Kbd, { keys: ['esc'] })),
      h('div', { className: 'k-pal-list', role: 'listbox' },
        items.length ? items.map(function (it, i) {
          var head = it.group !== last ? h('div', { className: 'k-pal-group', key: 'g' + i }, it.group) : null;
          last = it.group;
          return [head, h('div', { key: i, className: cx('k-pal-item', i === idx && 'is-active'), role: 'option', 'aria-selected': i === idx, onMouseEnter: function () { setIdx(i); } },
            it.tone ? h('span', { className: cx('k-side-dot', 'k-dot-' + it.tone) }) : h(Icon, { name: it.icon || 'chevron', size: 16 }),
            h('span', { className: 'k-pal-label' }, it.label),
            it.hint ? h('span', { className: 'k-pal-hint' }, it.hint) : null,
            it.shortcut ? h(Kbd, { keys: it.shortcut }) : null)];
        }) : h('div', { className: 'k-pal-empty' }, 'Nothing matches “' + q + '”. Press ↵ to search all mail.')));
  }

  function Toast(p) {
    return h('div', { className: 'k-toast', role: 'status' },
      p.icon ? h(Icon, { name: p.icon, size: 16 }) : null,
      h('span', null, p.children),
      p.action ? h('button', { type: 'button', className: 'k-toast-action', onClick: p.onAction },
        p.action, p.shortcut ? h(Kbd, { keys: Array.isArray(p.shortcut) ? p.shortcut : [p.shortcut] }) : null) : null);
  }

  var api = {
    Icon: Icon, Button: Button, Kbd: Kbd, Avatar: Avatar, LabelChip: LabelChip, SidebarItem: SidebarItem,
    MessageRow: MessageRow, MessageCard: MessageCard, AttachmentItem: AttachmentItem, AttachmentRail: AttachmentRail,
    ThreadView: ThreadView, CommandPalette: CommandPalette, Toast: Toast
  };
  window.Kite = Object.assign(window.Kite || {}, api);
})();
