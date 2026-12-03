import React, { useState, useEffect, useRef } from 'react';
import { useParams } from 'react-router-dom';
import { 
  Plus, 
  Trash2, 
  Edit3, 
  Search, 
  Filter, 
  Check, 
  Calendar, 
  Eye, 
  Save, 
  X,
  FileText,
  Clock,
  Globe,
  Languages,
  CheckCircle2,
  Circle,
  AlertTriangle,
  Users,
  Send,
  RotateCcw,
  RefreshCw,
  Layers
} from 'lucide-react';
import { ContentTypeSchema, ContentEntry, Locale } from '../types/schema';
import { cmsService, CurrentAdmin } from '../services/api';
import { DynamicZoneBuilder } from '../components/DynamicZoneBuilder';

interface ContentManagerProps {
  contentTypes: Record<string, ContentTypeSchema>;
}

interface ActiveEditor {
  sessionId: string;
  userName: string;
  userEmail: string;
  lastSeen: number;
}

export const ContentManager: React.FC<ContentManagerProps> = ({ contentTypes }) => {
  const { uid } = useParams<{ uid?: string }>();
  const activeUid = uid || Object.keys(contentTypes)[0] || '';
  const currentSchema = contentTypes[activeUid];

  const [entries, setEntries] = useState<ContentEntry[]>([]);
  const [locales, setLocales] = useState<Locale[]>([]);
  const [selectedLocale, setSelectedLocale] = useState<string>('all');
  const [loading, setLoading] = useState(false);
  const [editingEntry, setEditingEntry] = useState<ContentEntry | null>(null);
  const [isCreatingNew, setIsCreatingNew] = useState(false);
  const [entryLocale, setEntryLocale] = useState<string>('en');
  const [formData, setFormData] = useState<Record<string, any>>({});
  const [successMsg, setSuccessMsg] = useState<string | null>(null);
  const [actionLoading, setActionLoading] = useState(false);

  // Concurrency & Active Presence State
  const [activeEditors, setActiveEditors] = useState<ActiveEditor[]>([]);
  const [conflictError, setConflictError] = useState<{ message: string; currentUpdatedAt?: string } | null>(null);
  const initialUpdatedAtRef = useRef<string | null>(null);
  const sessionIdRef = useRef<string>(`session-${Math.random().toString(36).substring(2, 9)}`);
  const [currentUser, setCurrentUser] = useState<CurrentAdmin | null>(null);

  useEffect(() => {
    loadLocales();
    loadCurrentUser();
  }, []);

  useEffect(() => {
    if (activeUid) {
      loadEntries();
      setEditingEntry(null);
      setIsCreatingNew(false);
      setConflictError(null);
    }
  }, [activeUid, selectedLocale]);

  // Concurrency Heartbeat Presence
  useEffect(() => {
    if (!editingEntry || !activeUid) return;

    const entryId = editingEntry.documentId || editingEntry.id;
    const displayName = currentUser
      ? [currentUser.firstname, currentUser.lastname].filter(Boolean).join(' ') ||
        currentUser.username ||
        currentUser.email
      : 'Administrator';
    const sessionPayload = {
      sessionId: sessionIdRef.current,
      userName: displayName,
      userEmail: currentUser?.email || '',
    };

    const sendHeartbeat = async () => {
      try {
        const res = await cmsService.registerPresence(activeUid, entryId, sessionPayload);
        if (res && res.activeEditors) {
          setActiveEditors(res.activeEditors.filter((e) => e.sessionId !== sessionIdRef.current));
        }
      } catch (err) {
        // Silently continue if presence server is busy
      }
    };

    sendHeartbeat();
    const interval = setInterval(sendHeartbeat, 8000);

    return () => {
      clearInterval(interval);
      cmsService.leavePresence(activeUid, entryId, sessionIdRef.current).catch(() => {});
    };
  }, [editingEntry, activeUid, currentUser]);

  const loadLocales = async () => {
    try {
      const locs = await cmsService.getLocales();
      setLocales(locs || []);
      const def = locs.find((l) => l.isDefault);
      if (def) {
        setEntryLocale(def.code);
      }
    } catch (e) {
      console.error('Failed to load locales:', e);
    }
  };

  const loadCurrentUser = async () => {
    try {
      setCurrentUser(await cmsService.getCurrentUser());
    } catch (e) {
      // Presence labels fall back to a generic name if the profile is unavailable.
      console.error('Failed to load current admin:', e);
    }
  };

  const loadEntries = async () => {
    if (!activeUid) return;
    setLoading(true);
    try {
      const params: any = {};
      if (selectedLocale && selectedLocale !== 'all') {
        params.locale = selectedLocale;
      }
      const res = await cmsService.getEntries(activeUid, params);
      setEntries(res.data || []);
    } catch (e: any) {
      console.error(e);
      setEntries([]);
    } finally {
      setLoading(false);
    }
  };

  const handleStartCreate = (presetLocale?: string) => {
    const loc = presetLocale || (selectedLocale !== 'all' ? selectedLocale : (locales.find(l => l.isDefault)?.code || 'en'));
    setEntryLocale(loc);
    setFormData({ locale: loc });
    setIsCreatingNew(true);
    setEditingEntry(null);
    setConflictError(null);
    initialUpdatedAtRef.current = null;
  };

  const handleStartEdit = (entry: ContentEntry) => {
    setFormData({ ...entry });
    setEntryLocale(entry.locale || 'en');
    setEditingEntry(entry);
    setIsCreatingNew(false);
    setConflictError(null);
    initialUpdatedAtRef.current = entry.updatedAt || null;
  };

  const handleAddTranslation = (targetLocale: string) => {
    if (!editingEntry) return;
    const existingTrans = editingEntry.localizations?.find(l => l.locale === targetLocale);
    if (existingTrans) {
      handleStartEdit(existingTrans);
      return;
    }
    // Clone fields with same documentId for target locale
    const newDoc = {
      ...formData,
      documentId: editingEntry.documentId,
      locale: targetLocale,
    };
    delete newDoc.id;
    delete newDoc.publishedAt;
    delete newDoc.localizations;
    setFormData(newDoc);
    setEntryLocale(targetLocale);
    setIsCreatingNew(true);
    setEditingEntry(null);
    setConflictError(null);
    initialUpdatedAtRef.current = null;
  };

  // Draft & Publish Actions
  const handleSave = async (options: { publish?: boolean; forceOverwrite?: boolean } = {}) => {
    if (!activeUid) return;
    setActionLoading(true);
    setConflictError(null);

    try {
      const payload: any = {
        ...formData,
        locale: entryLocale,
      };

      if (!options.forceOverwrite && initialUpdatedAtRef.current) {
        payload._expectedUpdatedAt = initialUpdatedAtRef.current;
      }

      if (options.forceOverwrite) {
        payload._forceOverwrite = true;
      }

      let savedEntry: ContentEntry;

      if (isCreatingNew) {
        const res = await cmsService.createEntry(activeUid, payload, { locale: entryLocale });
        savedEntry = res.data;
        setSuccessMsg('Draft created successfully.');
      } else if (editingEntry) {
        const res = await cmsService.updateEntry(
          activeUid, 
          editingEntry.documentId || editingEntry.id, 
          payload, 
          { locale: entryLocale }
        );
        savedEntry = res.data;
        setSuccessMsg('Changes saved successfully.');
      } else {
        return;
      }

      // If user requested direct publish
      if (options.publish && savedEntry) {
        const targetId = savedEntry.documentId || savedEntry.id;
        await cmsService.publishEntry(activeUid, targetId, { locale: entryLocale });
        setSuccessMsg('Content published live successfully.');
      }

      setIsCreatingNew(false);
      setEditingEntry(null);
      loadEntries();
      setTimeout(() => setSuccessMsg(null), 3500);
    } catch (e: any) {
      if (e.response && e.response.status === 409) {
        setConflictError({
          message: 'This document was modified by another editor while you were working on it.',
          currentUpdatedAt: e.response.data?.currentUpdatedAt,
        });
      } else {
        alert(`Error saving entry: ${e.response?.data?.error?.message || e.message}`);
      }
    } finally {
      setActionLoading(false);
    }
  };

  const handlePublishEntry = async (entry: ContentEntry) => {
    setActionLoading(true);
    try {
      const targetId = entry.documentId || entry.id;
      await cmsService.publishEntry(activeUid, targetId, { locale: entry.locale });
      setSuccessMsg(`Entry #${entry.id} is now published.`);
      if (editingEntry && (editingEntry.id === entry.id || editingEntry.documentId === entry.documentId)) {
        setEditingEntry({ ...editingEntry, publishedAt: new Date().toISOString() });
      }
      loadEntries();
      setTimeout(() => setSuccessMsg(null), 3000);
    } catch (e: any) {
      alert(`Publish failed: ${e.response?.data?.error || e.message}`);
    } finally {
      setActionLoading(false);
    }
  };

  const handleUnpublishEntry = async (entry: ContentEntry) => {
    if (!confirm('Are you sure you want to unpublish this entry? It will no longer be visible on the public storefront.')) {
      return;
    }
    setActionLoading(true);
    try {
      const targetId = entry.documentId || entry.id;
      await cmsService.unpublishEntry(activeUid, targetId, { locale: entry.locale });
      setSuccessMsg(`Entry #${entry.id} has been unpublished to draft.`);
      if (editingEntry && (editingEntry.id === entry.id || editingEntry.documentId === entry.documentId)) {
        setEditingEntry({ ...editingEntry, publishedAt: null });
      }
      loadEntries();
      setTimeout(() => setSuccessMsg(null), 3000);
    } catch (e: any) {
      alert(`Unpublish failed: ${e.response?.data?.error || e.message}`);
    } finally {
      setActionLoading(false);
    }
  };

  const handleDelete = async (id: string | number) => {
    if (!confirm('Are you sure you want to delete this entry?')) return;
    try {
      await cmsService.deleteEntry(activeUid, id);
      setSuccessMsg('Entry deleted.');
      loadEntries();
      setTimeout(() => setSuccessMsg(null), 3000);
    } catch (e: any) {
      alert(`Error: ${e.message}`);
    }
  };

  const handleReloadLatest = async () => {
    if (!editingEntry) return;
    try {
      const res = await cmsService.getEntry(activeUid, editingEntry.documentId || editingEntry.id, { locale: entryLocale });
      if (res && res.data) {
        handleStartEdit(res.data);
      }
    } catch (err: any) {
      alert(`Failed to reload latest: ${err.message}`);
    }
  };

  if (!currentSchema) {
    return (
      <div className="flex-1 flex items-center justify-center text-sm text-[#666687]">
        No collection types available. Create one in Content-Type Builder.
      </div>
    );
  }

  const attributeKeys = Object.keys(currentSchema.attributes);
  const isCurrentlyPublished = !!editingEntry?.publishedAt;

  return (
    <div className="flex-1 flex flex-col bg-[#f6f6f9] overflow-hidden">
      {/* Top Banner / Notification */}
      {successMsg && (
        <div className="m-4 mb-0 p-3 bg-emerald-50 border border-emerald-200 rounded-lg flex items-center gap-2 text-emerald-800 text-xs shadow-xs">
          <Check className="w-4 h-4 text-emerald-600 flex-shrink-0" />
          <span>{successMsg}</span>
        </div>
      )}

      {/* Header bar */}
      <div className="bg-white border-b border-[#eaeaef] px-8 py-5 flex items-center justify-between">
        <div>
          <h1 className="text-xl font-bold text-[#32324d] flex items-center gap-2">
            <span>{currentSchema.info.displayName}</span>
            <span className="text-xs bg-slate-100 text-slate-600 px-2 py-0.5 rounded-full font-mono font-normal">
              {entries.length} entries
            </span>
          </h1>
          <p className="text-xs text-[#666687] mt-0.5">
            Manage, draft, publish, and localize your collection content.
          </p>
        </div>

        <div className="flex items-center gap-3">
          {/* Locale Selector Filter */}
          <div className="flex items-center gap-2 bg-[#f6f6f9] border border-[#dcdce4] rounded-lg px-2.5 py-1.5 text-xs">
            <Globe className="w-3.5 h-3.5 text-indigo-600" />
            <span className="text-[#666687] font-medium">Locale:</span>
            <select
              value={selectedLocale}
              onChange={(e) => setSelectedLocale(e.target.value)}
              className="bg-transparent text-xs font-semibold text-[#32324d] focus:outline-none cursor-pointer"
            >
              <option value="all">All Locales</option>
              {locales.map((loc) => (
                <option key={loc.code} value={loc.code}>
                  {loc.name} {loc.isDefault ? '(Default)' : ''}
                </option>
              ))}
            </select>
          </div>

          {!isCreatingNew && !editingEntry && (
            <button
              onClick={() => handleStartCreate()}
              className="flex items-center gap-2 px-4 py-2 bg-[#4945ff] text-white text-xs font-semibold rounded-lg hover:bg-[#2f27fd] transition shadow-sm"
            >
              <Plus className="w-4 h-4" />
              Create New Entry
            </button>
          )}
        </div>
      </div>

      {/* Body: Either Table View OR Edit Form */}
      <div className="flex-1 overflow-y-auto p-8">
        {isCreatingNew || editingEntry ? (
          /* Dynamic Form View */
          <div className="max-w-4xl mx-auto bg-white rounded-xl border border-[#eaeaef] shadow-sm p-6">
            {/* Form Header with Status & Active Presence */}
            <div className="flex items-center justify-between pb-4 border-b border-[#eaeaef] mb-6">
              <div className="flex items-center gap-3">
                <div>
                  <h2 className="text-base font-bold text-[#32324d] flex items-center gap-2">
                    <span>{isCreatingNew ? 'Create an entry' : `Edit entry #${editingEntry?.id}`}</span>
                    <span className="text-xs px-2 py-0.5 bg-indigo-50 text-indigo-700 border border-indigo-200 rounded font-mono uppercase">
                      {entryLocale}
                    </span>
                    {/* Status Badge */}
                    {isCurrentlyPublished ? (
                      <span className="px-2.5 py-0.5 rounded-full text-[11px] font-semibold bg-emerald-50 text-emerald-700 border border-emerald-200 flex items-center gap-1">
                        <CheckCircle2 className="w-3 h-3 text-emerald-600" /> Published
                      </span>
                    ) : (
                      <span className="px-2.5 py-0.5 rounded-full text-[11px] font-semibold bg-amber-50 text-amber-700 border border-amber-200 flex items-center gap-1">
                        <Circle className="w-2.5 h-2.5 fill-amber-500 text-amber-500" /> Draft
                      </span>
                    )}
                  </h2>
                  {editingEntry && (
                    <p className="text-[11px] text-[#8e8ea9] font-mono mt-0.5">
                      Document ID: {editingEntry.documentId}
                    </p>
                  )}
                </div>
              </div>

              {/* Active Collaborators Indicator (همزمانی) */}
              <div className="flex items-center gap-3">
                {activeEditors.length > 0 && (
                  <div className="flex items-center gap-1.5 px-2.5 py-1 bg-indigo-50 border border-indigo-200 rounded-full text-indigo-700 text-xs">
                    <Users className="w-3.5 h-3.5 text-indigo-600 animate-pulse" />
                    <span className="font-medium">
                      {activeEditors.length} collaborator{activeEditors.length > 1 ? 's' : ''} editing
                    </span>
                  </div>
                )}

                <button
                  onClick={() => {
                    setIsCreatingNew(false);
                    setEditingEntry(null);
                    setConflictError(null);
                  }}
                  className="text-slate-400 hover:text-slate-600 p-1"
                >
                  <X className="w-5 h-5" />
                </button>
              </div>
            </div>

            {/* Concurrency Conflict Banner (همزمانی) */}
            {conflictError && (
              <div className="mb-6 p-4 bg-rose-50 border border-rose-200 rounded-xl flex items-start gap-3 text-xs text-rose-800 animate-in fade-in">
                <AlertTriangle className="w-5 h-5 text-rose-600 flex-shrink-0 mt-0.5" />
                <div className="flex-1">
                  <h4 className="font-bold text-sm text-rose-900">
                    Concurrency Conflict Detected (تداخل همزمانی ویرایش)
                  </h4>
                  <p className="mt-1 text-rose-700">
                    {conflictError.message}
                  </p>
                  <div className="flex items-center gap-3 mt-3">
                    <button
                      type="button"
                      onClick={handleReloadLatest}
                      className="flex items-center gap-1.5 px-3 py-1.5 bg-rose-600 text-white font-semibold rounded-lg hover:bg-rose-700 transition"
                    >
                      <RefreshCw className="w-3.5 h-3.5" />
                      Reload Latest Changes
                    </button>
                    <button
                      type="button"
                      onClick={() => handleSave({ forceOverwrite: true })}
                      className="px-3 py-1.5 bg-white border border-rose-300 text-rose-700 font-semibold rounded-lg hover:bg-rose-100 transition"
                    >
                      Force Overwrite Anyway
                    </button>
                  </div>
                </div>
              </div>
            )}

            {/* Translation / Localization Bar */}
            <div className="mb-6 p-3.5 bg-slate-50 border border-slate-200 rounded-lg flex items-center justify-between">
              <div className="flex items-center gap-2 text-xs text-[#32324d]">
                <Languages className="w-4 h-4 text-indigo-600" />
                <span className="font-semibold">Entry Language:</span>
                <select
                  value={entryLocale}
                  onChange={(e) => setEntryLocale(e.target.value)}
                  className="bg-white border border-[#dcdce4] rounded px-2 py-1 text-xs font-medium focus:ring-1 focus:ring-indigo-500"
                >
                  {locales.map((loc) => (
                    <option key={loc.code} value={loc.code}>
                      {loc.name} {loc.isDefault ? '(Default)' : ''}
                    </option>
                  ))}
                </select>
              </div>

              {editingEntry && locales.length > 1 && (
                <div className="flex items-center gap-1.5 text-xs">
                  <span className="text-[11px] text-[#666687]">Translate into:</span>
                  {locales
                    .filter((l) => l.code !== entryLocale)
                    .map((target) => (
                      <button
                        key={target.code}
                        type="button"
                        onClick={() => handleAddTranslation(target.code)}
                        className="px-2 py-0.5 text-[11px] font-semibold bg-white border border-indigo-200 text-indigo-600 rounded hover:bg-indigo-50 transition"
                      >
                        +{target.code.toUpperCase()}
                      </button>
                    ))}
                </div>
              )}
            </div>

            {/* Form Fields & Dynamic Zone Drag & Drop */}
            <div className="space-y-6">
              {attributeKeys.map((key) => {
                const attr = currentSchema.attributes[key];

                // Is Dynamic Zone or Blocks Layout
                const isDynamicZone = 
                  attr.type === 'dynamiczone' || 
                  (attr.type === 'json' && (key === 'blocks' || key === 'layout'));

                if (isDynamicZone) {
                  const blocksVal = Array.isArray(formData[key]) 
                    ? formData[key] 
                    : (typeof formData[key] === 'string' ? (() => { try { return JSON.parse(formData[key]); } catch { return []; } })() : []);

                  return (
                    <div key={key} className="pt-2">
                      <DynamicZoneBuilder
                        fieldName={key}
                        blocks={blocksVal}
                        onChange={(newBlocks) => setFormData({ ...formData, [key]: newBlocks })}
                        allowedComponents={attr.components}
                      />
                    </div>
                  );
                }

                // Standard Attributes
                return (
                  <div key={key}>
                    <label className="block text-xs font-semibold text-[#32324d] mb-1.5 flex items-center gap-1">
                      <span>{key}</span>
                      {attr.required && <span className="text-red-500">*</span>}
                      <span className="text-[10px] text-slate-400 font-normal">({attr.type})</span>
                    </label>

                    {attr.type === 'text' || attr.type === 'richtext' ? (
                      <textarea
                        rows={4}
                        value={formData[key] || ''}
                        onChange={(e) => setFormData({ ...formData, [key]: e.target.value })}
                        className="w-full px-3 py-2 text-xs border border-[#dcdce4] rounded-lg focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                        placeholder={`Enter ${key}...`}
                      />
                    ) : attr.type === 'boolean' ? (
                      <input
                        type="checkbox"
                        checked={!!formData[key]}
                        onChange={(e) => setFormData({ ...formData, [key]: e.target.checked })}
                        className="h-4 w-4 text-[#4945ff] rounded focus:ring-[#4945ff]"
                      />
                    ) : attr.type === 'integer' || attr.type === 'float' ? (
                      <input
                        type="number"
                        value={formData[key] ?? ''}
                        onChange={(e) => setFormData({ ...formData, [key]: Number(e.target.value) })}
                        className="w-full px-3 py-2 text-xs border border-[#dcdce4] rounded-lg focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                      />
                    ) : attr.type === 'json' ? (
                      <textarea
                        rows={3}
                        value={typeof formData[key] === 'object' ? JSON.stringify(formData[key], null, 2) : (formData[key] || '')}
                        onChange={(e) => {
                          try {
                            const parsed = JSON.parse(e.target.value);
                            setFormData({ ...formData, [key]: parsed });
                          } catch {
                            setFormData({ ...formData, [key]: e.target.value });
                          }
                        }}
                        className="w-full px-3 py-2 text-xs font-mono border border-[#dcdce4] rounded-lg focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                        placeholder="{}"
                      />
                    ) : (
                      <input
                        type="text"
                        value={formData[key] || ''}
                        onChange={(e) => setFormData({ ...formData, [key]: e.target.value })}
                        className="w-full px-3 py-2 text-xs border border-[#dcdce4] rounded-lg focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                        placeholder={`Enter ${key}...`}
                      />
                    )}
                  </div>
                );
              })}
            </div>

            {/* Bottom Publishing Action Bar */}
            <div className="flex items-center justify-between pt-6 mt-8 border-t border-[#eaeaef]">
              <div>
                {editingEntry && (
                  <button
                    type="button"
                    onClick={() => handleDelete(editingEntry.id)}
                    className="flex items-center gap-1.5 px-3 py-2 text-xs font-semibold text-rose-600 hover:bg-rose-50 rounded-lg transition"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    <span>Delete Entry</span>
                  </button>
                )}
              </div>

              <div className="flex items-center gap-3">
                <button
                  type="button"
                  onClick={() => {
                    setIsCreatingNew(false);
                    setEditingEntry(null);
                    setConflictError(null);
                  }}
                  className="px-4 py-2 bg-slate-100 text-slate-700 text-xs font-semibold rounded-lg hover:bg-slate-200 transition"
                >
                  Cancel
                </button>

                {/* If already published, offer Unpublish button */}
                {isCurrentlyPublished && (
                  <button
                    type="button"
                    disabled={actionLoading}
                    onClick={() => handleUnpublishEntry(editingEntry!)}
                    className="px-4 py-2 bg-amber-50 border border-amber-200 text-amber-800 text-xs font-semibold rounded-lg hover:bg-amber-100 transition flex items-center gap-2"
                  >
                    <RotateCcw className="w-3.5 h-3.5 text-amber-600" />
                    <span>Unpublish (to Draft)</span>
                  </button>
                )}

                {/* Save Draft */}
                <button
                  type="button"
                  disabled={actionLoading}
                  onClick={() => handleSave({ publish: false })}
                  className="px-4 py-2 bg-white border border-[#dcdce4] text-[#32324d] text-xs font-semibold rounded-lg hover:bg-slate-50 transition flex items-center gap-2 shadow-2xs"
                >
                  <Save className="w-3.5 h-3.5 text-slate-500" />
                  <span>Save Draft</span>
                </button>

                {/* Publish Live */}
                <button
                  type="button"
                  disabled={actionLoading}
                  onClick={() => handleSave({ publish: true })}
                  className="px-5 py-2 bg-[#4945ff] text-white text-xs font-semibold rounded-lg hover:bg-[#2f27fd] transition flex items-center gap-2 shadow-sm"
                >
                  <Send className="w-3.5 h-3.5" />
                  <span>{isCurrentlyPublished ? 'Save & Republish' : 'Publish Live'}</span>
                </button>
              </div>
            </div>
          </div>
        ) : (
          /* Table List View */
          <div className="bg-white rounded-xl border border-[#eaeaef] shadow-sm overflow-hidden">
            {loading ? (
              <div className="p-12 text-center text-xs text-[#666687] flex items-center justify-center gap-2">
                <Clock className="w-4 h-4 animate-spin text-[#4945ff]" />
                Loading entries from Rust engine...
              </div>
            ) : entries.length === 0 ? (
              <div className="p-12 text-center text-xs text-[#666687]">
                <FileText className="w-8 h-8 text-slate-300 mx-auto mb-2" />
                No content entries found for this locale. Click "Create New Entry" to add one.
              </div>
            ) : (
              <table className="w-full text-left text-xs">
                <thead className="bg-[#f6f6f9] border-b border-[#eaeaef] text-[#666687] font-semibold uppercase tracking-wider text-[10px]">
                  <tr>
                    <th className="py-3 px-4 w-16">ID</th>
                    <th className="py-3 px-4 w-28">Status</th>
                    <th className="py-3 px-4 w-28">Locale</th>
                    {attributeKeys.slice(0, 3).map((k) => (
                      <th key={k} className="py-3 px-4">
                        {k}
                      </th>
                    ))}
                    <th className="py-3 px-4">Updated At</th>
                    <th className="py-3 px-4 text-right">Actions</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-[#eaeaef]">
                  {entries.map((entry) => {
                    const isPub = !!entry.publishedAt;
                    return (
                      <tr key={entry.id} className="hover:bg-slate-50/70 transition">
                        <td className="py-3.5 px-4 font-mono text-[#666687]">#{entry.id}</td>

                        {/* Status Column */}
                        <td className="py-3.5 px-4">
                          {isPub ? (
                            <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-[10px] font-bold bg-emerald-50 text-emerald-700 border border-emerald-200">
                              <CheckCircle2 className="w-3 h-3 text-emerald-600" />
                              <span>PUBLISHED</span>
                            </span>
                          ) : (
                            <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-[10px] font-bold bg-amber-50 text-amber-700 border border-amber-200">
                              <Circle className="w-2.5 h-2.5 fill-amber-500 text-amber-500" />
                              <span>DRAFT</span>
                            </span>
                          )}
                        </td>

                        {/* Locale Column */}
                        <td className="py-3.5 px-4">
                          <div className="flex items-center gap-1.5 flex-wrap">
                            <span className="px-2 py-0.5 rounded text-[10px] font-bold uppercase bg-indigo-50 text-indigo-700 border border-indigo-200">
                              {entry.locale || 'en'}
                            </span>
                            {entry.localizations && entry.localizations.length > 0 && (
                              <span className="text-[10px] text-slate-400 font-mono">
                                +{entry.localizations.map((l: any) => l.locale.toUpperCase()).join(', ')}
                              </span>
                            )}
                          </div>
                        </td>

                        {/* Attribute Columns */}
                        {attributeKeys.slice(0, 3).map((k) => {
                          const val = entry[k];
                          let display = '-';
                          if (Array.isArray(val)) {
                            display = `[${val.length} ${k === 'blocks' ? 'blocks' : 'items'}]`;
                          } else if (typeof val === 'object' && val !== null) {
                            display = JSON.stringify(val);
                          } else if (val !== undefined && val !== null) {
                            display = String(val);
                          }
                          return (
                            <td key={k} className="py-3.5 px-4 font-medium text-[#32324d] max-w-xs truncate">
                              {display}
                            </td>
                          );
                        })}

                        <td className="py-3.5 px-4 text-[#666687] text-[11px] font-mono">
                          {new Date(entry.updatedAt).toLocaleDateString()}
                        </td>

                        {/* Row Action Buttons */}
                        <td className="py-3.5 px-4 text-right space-x-2">
                          {/* Quick Publish / Unpublish Toggle */}
                          {isPub ? (
                            <button
                              onClick={() => handleUnpublishEntry(entry)}
                              className="text-slate-400 hover:text-amber-600 p-1 rounded transition"
                              title="Unpublish back to Draft"
                            >
                              <RotateCcw className="w-3.5 h-3.5" />
                            </button>
                          ) : (
                            <button
                              onClick={() => handlePublishEntry(entry)}
                              className="text-slate-400 hover:text-emerald-600 p-1 rounded transition"
                              title="Publish Live"
                            >
                              <Send className="w-3.5 h-3.5" />
                            </button>
                          )}

                          <button
                            onClick={() => handleStartEdit(entry)}
                            className="text-slate-400 hover:text-[#4945ff] p-1 rounded transition"
                            title="Edit"
                          >
                            <Edit3 className="w-3.5 h-3.5" />
                          </button>

                          <button
                            onClick={() => handleDelete(entry.id)}
                            className="text-slate-400 hover:text-red-600 p-1 rounded transition"
                            title="Delete"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            )}
          </div>
        )}
      </div>
    </div>
  );
};
