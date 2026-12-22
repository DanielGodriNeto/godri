(function (T) {
  "use strict";
  const S = T.store, U = T.util;
  const send = (c, f) => T.ipc.send(c, f);

  /* What the core says about the active tab's site: {host, zoom, images, imagesOverride, imagesDefault, scripts, neverHibernate, scriptsSupported}. */
  const IMAGE_MODES = [["load", "Carregar imagens"], ["third-party", "Bloquear imagens de terceiros"], ["all", "Bloquear todas as imagens"]];
  const site = () => S.get().site || null;
  const custom = (s) => !!s && (s.zoom != null || !!s.imagesOverride || !s.scripts || !!s.neverHibernate);
  let lastPaintKey = null;

  function paint(btn, internal) {
    const s = site();
    const c = custom(s);
    const key = (internal || !s ? "0" : "1") + "|" + (s ? s.host : "") + "|" + (c ? "1" : "0");
    if (key === lastPaintKey) return;
    lastPaintKey = key;
    btn.style.display = internal || !s ? "none" : "";
    btn.classList.toggle("on", c);
    btn.title = s ? (c ? "Ações de " + s.host + " (com ajustes)" : "Ações de " + s.host) : "Ações deste site";
  }

  function menu(anchor) {
    const s = site(), t = S.activeTab();
    if (!s || !t || U.isInternal(t.url)) return T.toast.show("Esta página não tem ações por site.");
    const dz = T.store.settings().defaultZoom || 1;
    const pct = Math.round((t.zoom || 1) * 100);
    T.menus.showAt(anchor, [
      { header: s.host },
      { label: "Zoom do site: " + pct + "%" + (s.zoom != null ? " (lembrado)" : ""), icon: "zoom", disabled: true },
      { label: "Redefinir zoom (" + Math.round(dz * 100) + "%)", icon: "zoom", disabled: Math.abs((t.zoom || 1) - dz) < 0.005 && s.zoom == null, onClick: () => T.actions.setZoom(dz) },
      { sep: true },
      ...IMAGE_MODES.map(([v, label]) => ({
        label: label + (v === s.imagesDefault ? " (padrão)" : ""),
        checked: s.images === v,
        onClick: () => send("site_pref", { images: v }),
      })),
      { label: s.scriptsSupported || !s.scripts ? "Executar scripts" : "Executar scripts (só em abas Chromium)", checked: s.scripts, disabled: s.scripts && !s.scriptsSupported, onClick: () => send("site_pref", { scripts: !s.scripts }) },
      { label: "Nunca hibernar", checked: !!s.neverHibernate, onClick: () => send("site_pref", { never_hibernate: !s.neverHibernate }) },
      { sep: true },
      { label: "Picture-in-Picture do vídeo", icon: "external", onClick: () => send("picture_in_picture") },
      { label: "Instalar site como app", icon: "window", onClick: () => send("pwa_install") },
      { sep: true },
      { label: "Redefinir tudo neste site", icon: "undo", disabled: !custom(s), onClick: () => send("site_pref", { reset: true }) },
    ], "right");
  }

  T.siteActions = { paint, menu };
})((window.T = window.T || {}));
