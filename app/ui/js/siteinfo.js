(function (T) {
  "use strict";
  const send = (c, f) => T.ipc.send(c, f);
  const KINDS = { camera: "Câmera", microphone: "Microfone", geolocation: "Localização", notifications: "Notificações", clipboard: "Área de transferência", multiple_downloads: "Vários downloads" };
  let waiting = null;

  /* Only asks the core about the active tab; nothing leaves the machine. */
  function open(anchor) {
    if (!anchor) return;
    waiting = anchor;
    send("site_info");
  }

  function permissionItems(info) {
    const list = Array.isArray(info.permissions) ? info.permissions : [];
    const items = [{ header: "Permissões do site" }];
    if (!list.length) {
      items.push({ label: "Nenhuma permissão guardada", icon: "info", disabled: true });
    } else {
      list.forEach((p) => {
        items.push({
          label: (KINDS[p.kind] || p.kind) + ": " + (p.decision === "allow" ? "permitido" : "bloqueado"),
          icon: "undo",
          onClick: () => send("permission_revoke", { origin: info.origin, kind: p.kind }),
        });
      });
    }
    items.push({ label: "Redefinir permissões", icon: "undo", disabled: !list.length, onClick: () => send("permission_revoke", { origin: info.origin }) });
    return items;
  }

  function onInfo(info) {
    const anchor = waiting;
    waiting = null;
    if (!anchor || !anchor.isConnected) return;
    if (!info || !info.host) return T.toast.show("Esta página não tem informações de site.");
    const https = !!info.https;
    const issuer = info.certificateIssuer ? String(info.certificateIssuer) : "indisponível";
    T.menus.showAt(anchor, [
      { header: info.host },
      { label: "Conexão: " + (https ? "HTTPS (segura)" : "HTTP (não segura)"), icon: https ? "lock" : "warn", disabled: true },
      { label: "Certificado: " + issuer, icon: "info", disabled: true },
      { label: "Bloqueios nesta página: " + (info.blocked || 0), icon: "shield", disabled: true },
      { sep: true },
      ...permissionItems(info),
      { sep: true },
      { label: "Limpar dados do site", icon: "trash", danger: true, disabled: !info.clearDataSupported, onClick: () => send("site_clear_data") },
    ], "left");
  }

  T.siteInfo = { open, onInfo };
})((window.T = window.T || {}));
