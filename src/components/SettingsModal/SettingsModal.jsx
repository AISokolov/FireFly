import { useEffect, useState } from "react";
import { getName, getTauriVersion, getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { save, open } from "@tauri-apps/plugin-dialog";
import "./SettingsModal.css";

function SettingsModal({ isOpen, onClose, repositoryUrl, onImportSession }) {
    const [info, setInfo] = useState(null);
    const [feedback, setFeedback] = useState("");
    const [confirming, setConfirming] = useState(false);
    const [busy, setBusy] = useState(false);
    const [backupPassword, setBackupPassword] = useState("");
    const [pendingImport, setPendingImport] = useState(null);

    useEffect(() => {
        if (!isOpen || info) return;
        Promise.all([getName(), getVersion(), getTauriVersion(), invoke("system_info")])
            .then(([name, version, tauriVersion, system]) => setInfo({ name, version, tauriVersion, ...system }))
            .catch((error) => setFeedback(`Could not read application information: ${error}`));
    }, [isOpen, info]);

    const clearCache = async () => {
        setBusy(true);
        setFeedback("");
        try {
            await invoke("clear_browser_cache");
            setFeedback("Browser cache cleared. Open websites may need to reload.");
            setConfirming(false);
        } catch (error) {
            setFeedback(`Cache could not be cleared: ${error}`);
        } finally { setBusy(false); }
    };

    const exportBackup = async () => {
        setBusy(true); setFeedback("");
        try {
            const path = await save({ defaultPath: "FireFly.firefly-backup", filters: [{ name: "FireFly Backup", extensions: ["firefly-backup"] }] });
            if (!path) return;
            await invoke("export_backup", { password: backupPassword, path });
            setFeedback("Encrypted configuration backup saved. WebView2 cookies and login state are not included.");
        } catch (error) { setFeedback(String(error)); } finally { setBusy(false); }
    };

    const chooseBackup = async () => {
        try {
            const path = await open({ multiple: false, filters: [{ name: "FireFly Backup", extensions: ["firefly-backup"] }] });
            if (path) setPendingImport(path);
        } catch (error) { setFeedback(String(error)); }
    };

    const importBackup = async (mode) => {
        setBusy(true); setFeedback("");
        try {
            const imported = await invoke("inspect_backup", { path: pendingImport, password: backupPassword });
            const current = await invoke("load_tab_session");
            let merged = imported;
            if (mode === "merge") {
                const ids = new Set(current.tabs.map((t) => t.id));
                const remap = new Map(imported.tabs.map((t) => [t.id, ids.has(t.id) ? crypto.randomUUID() : t.id]));
                const tabs = [...current.tabs, ...imported.tabs.map((t) => ({ ...t, id: remap.get(t.id) }))];
                const folders = (imported.layout?.folders ?? []).map((f) => ({ ...f, id: crypto.randomUUID(), tabIds: f.tabIds.map((id) => remap.get(id)).filter(Boolean) }));
                merged = { ...current, tabs, layout: { rootIds: [...(current.layout?.rootIds ?? []), ...folders.map(f => f.id), ...(imported.layout?.rootIds ?? []).filter(id => remap.has(id)).map(id => remap.get(id))], folders: [...(current.layout?.folders ?? []), ...folders] }, recentlyClosed: [...(current.recentlyClosed ?? []), ...(imported.recentlyClosed ?? []).map(t => ({ ...t, id: crypto.randomUUID() }))] };
            }
            await onImportSession(merged);
            setFeedback(`Imported ${imported.tabs.length} tabs. Browser logins require reauthentication.`);
            setPendingImport(null);
        } catch (error) { setFeedback(`Import failed: ${error}`); } finally { setBusy(false); }
    };

    if (!isOpen) return null;
    return (
        <div className="modal-overlay" onClick={onClose}>
            <section className="settings-modal" role="dialog" aria-modal="true" aria-labelledby="settings-title" onClick={(event) => event.stopPropagation()}>
                <div className="panel-heading"><h2 id="settings-title">Settings</h2><button className="panel-close" onClick={onClose} aria-label="Close settings">×</button></div>
                <section className="settings-section">
                    <h3>Backup and restore</h3>
                    <p>Encrypted backups include tabs, folders, preferences, and recently closed tabs. WebView2 cookies and authentication are managed separately and require signing in again after transfer.</p>
                    <label className="backup-password">Backup password <input type="password" placeholder="At least 8 characters" value={backupPassword} onChange={(e) => setBackupPassword(e.target.value)} autoComplete="new-password" /></label>
                    <div className="backup-actions"><button className="primary-action" disabled={busy || backupPassword.length < 8} onClick={exportBackup}>Export encrypted backup</button>
                    <button className="secondary-action" disabled={busy} onClick={chooseBackup}>Import Backup</button></div>
                    {pendingImport && <div className="cache-confirm"><span>Selected backup: {pendingImport}. Choose how to apply its {`configuration`}.</span><button disabled={busy} onClick={() => importBackup("replace")}>Replace current data</button><button disabled={busy} onClick={() => importBackup("merge")}>Merge with current data</button><button disabled={busy} onClick={() => setPendingImport(null)}>Cancel</button></div>}
                    {feedback && <p className="settings-feedback" role="status">{feedback}</p>}
                </section>
                <section className="settings-section">
                    <h3>Browser data</h3>
                    <p>Remove cached website resources. Cookies, logins, saved tabs, preferences, and recently closed tabs are preserved.</p>
                    {!confirming ? <button className="primary-action" onClick={() => setConfirming(true)}>Clear Browser Cache</button> : (
                        <div className="cache-confirm" role="alert"><span>Cached resources will be removed and websites may need to reload.</span><button onClick={clearCache} disabled={busy}>{busy ? "Clearing…" : "Clear cache"}</button><button onClick={() => setConfirming(false)} disabled={busy}>Cancel</button></div>
                    )}
                    {feedback && <p className="settings-feedback" role="status">{feedback}</p>}
                </section>
                <section className="settings-section">
                    <h3>About FireFly</h3>
                    <p>A lightweight desktop browser overlay for multitasking on a single display.</p>
                    <dl className="about-grid">
                        <dt>Application</dt><dd>{info?.name ?? "Loading…"}</dd>
                        <dt>Version</dt><dd>{info?.version ?? "—"}</dd>
                        <dt>Tauri</dt><dd>{info?.tauriVersion ?? "—"}</dd>
                        <dt>Operating system</dt><dd>{info?.os ?? "—"}</dd>
                        <dt>Architecture</dt><dd>{info?.arch ?? "—"}</dd>
                    </dl>
                    {repositoryUrl && <button className="secondary-action" onClick={() => openUrl(repositoryUrl)}>Open project repository</button>}
                </section>
            </section>
        </div>
    );
}

export default SettingsModal;
