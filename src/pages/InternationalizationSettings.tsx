import React, { useState, useEffect } from 'react';
import { 
  Globe, 
  Plus, 
  Trash2, 
  Check, 
  Star, 
  AlertCircle, 
  Clock,
  Languages
} from 'lucide-react';
import { Locale, IsoLocale } from '../types/schema';
import { cmsService } from '../services/api';

export const InternationalizationSettings: React.FC = () => {
  const [locales, setLocales] = useState<Locale[]>([]);
  const [isoLocales, setIsoLocales] = useState<IsoLocale[]>([]);
  const [loading, setLoading] = useState(true);
  const [isAdding, setIsAdding] = useState(false);
  const [selectedIso, setSelectedIso] = useState('fa');
  const [customName, setCustomName] = useState('Persian (fa)');
  const [isDefault, setIsDefault] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);

  useEffect(() => {
    loadData();
  }, []);

  const loadData = async () => {
    setLoading(true);
    try {
      const [locs, isos] = await Promise.all([
        cmsService.getLocales(),
        cmsService.getIsoLocales().catch(() => [
          { code: 'en', name: 'English (en)' },
          { code: 'fa', name: 'Persian (fa)' },
          { code: 'fr', name: 'French (fr)' },
          { code: 'de', name: 'German (de)' },
          { code: 'es', name: 'Spanish (es)' },
          { code: 'ar', name: 'Arabic (ar)' },
        ]),
      ]);
      setLocales(locs || []);
      setIsoLocales(isos || []);
    } catch (e: any) {
      setErrorMsg(e.message || 'Failed to load locales');
    } finally {
      setLoading(false);
    }
  };

  const handleIsoSelect = (code: string) => {
    setSelectedIso(code);
    const found = isoLocales.find((i) => i.code === code);
    if (found) {
      setCustomName(found.name);
    }
  };

  const handleCreateLocale = async (e: React.FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    try {
      await cmsService.createLocale({
        code: selectedIso,
        name: customName,
        isDefault,
      });
      setSuccessMsg(`Locale "${customName}" created successfully!`);
      setIsAdding(false);
      loadData();
      setTimeout(() => setSuccessMsg(null), 3000);
    } catch (e: any) {
      setErrorMsg(e.response?.data?.error?.message || e.message || 'Failed to create locale');
    }
  };

  const handleSetDefault = async (loc: Locale) => {
    if (loc.isDefault) return;
    try {
      await cmsService.updateLocale(loc.id, { isDefault: true });
      setSuccessMsg(`"${loc.name}" is now the default locale.`);
      loadData();
      setTimeout(() => setSuccessMsg(null), 3000);
    } catch (e: any) {
      setErrorMsg(e.response?.data?.error?.message || e.message);
    }
  };

  const handleDeleteLocale = async (loc: Locale) => {
    if (loc.isDefault) {
      alert('Cannot delete the default locale.');
      return;
    }
    if (!confirm(`Are you sure you want to delete locale "${loc.name}"?`)) return;
    try {
      await cmsService.deleteLocale(loc.id);
      setSuccessMsg(`Locale "${loc.name}" deleted.`);
      loadData();
      setTimeout(() => setSuccessMsg(null), 3000);
    } catch (e: any) {
      setErrorMsg(e.response?.data?.error?.message || e.message);
    }
  };

  return (
    <div className="flex-1 flex flex-col bg-[#f6f6f9] overflow-y-auto">
      {/* Header */}
      <div className="bg-white border-b border-[#eaeaef] px-8 py-5 flex items-center justify-between">
        <div>
          <h1 className="text-xl font-bold text-[#32324d] flex items-center gap-2">
            <Globe className="w-5 h-5 text-indigo-600" />
            <span>Internationalization (i18n)</span>
          </h1>
          <p className="text-xs text-[#666687] mt-0.5">
            Configure system locales, default language, and multi-lingual content translations.
          </p>
        </div>

        <button
          onClick={() => setIsAdding(!isAdding)}
          className="flex items-center gap-2 px-4 py-2 bg-[#4945ff] text-white text-xs font-semibold rounded-lg hover:bg-[#2f27fd] transition shadow-sm"
        >
          <Plus className="w-4 h-4" />
          Add new locale
        </button>
      </div>

      <div className="p-8 max-w-4xl space-y-6">
        {/* Alerts */}
        {successMsg && (
          <div className="p-3 bg-emerald-50 border border-emerald-200 rounded-lg flex items-center gap-2 text-emerald-800 text-xs">
            <Check className="w-4 h-4 text-emerald-600 flex-shrink-0" />
            <span>{successMsg}</span>
          </div>
        )}
        {errorMsg && (
          <div className="p-3 bg-red-50 border border-red-200 rounded-lg flex items-center gap-2 text-red-800 text-xs">
            <AlertCircle className="w-4 h-4 text-red-600 flex-shrink-0" />
            <span>{errorMsg}</span>
          </div>
        )}

        {/* Add Locale Modal / Card */}
        {isAdding && (
          <form
            onSubmit={handleCreateLocale}
            className="bg-white rounded-xl border border-indigo-200 shadow-md p-6 space-y-4"
          >
            <div className="flex items-center justify-between pb-3 border-b border-slate-100">
              <h2 className="text-sm font-bold text-[#32324d] flex items-center gap-2">
                <Languages className="w-4 h-4 text-indigo-600" />
                Add a new locale
              </h2>
              <button
                type="button"
                onClick={() => setIsAdding(false)}
                className="text-xs text-slate-400 hover:text-slate-600"
              >
                Cancel
              </button>
            </div>

            <div className="grid grid-cols-2 gap-4">
              <div>
                <label className="block text-xs font-semibold text-[#32324d] mb-1">
                  Locales (ISO standard)
                </label>
                <select
                  value={selectedIso}
                  onChange={(e) => handleIsoSelect(e.target.value)}
                  className="w-full px-3 py-2 text-xs border border-[#dcdce4] rounded-lg focus:ring-2 focus:ring-indigo-500 focus:outline-none"
                >
                  {isoLocales.map((i) => (
                    <option key={i.code} value={i.code}>
                      {i.name} ({i.code})
                    </option>
                  ))}
                </select>
              </div>

              <div>
                <label className="block text-xs font-semibold text-[#32324d] mb-1">
                  Locale display name
                </label>
                <input
                  type="text"
                  value={customName}
                  onChange={(e) => setCustomName(e.target.value)}
                  className="w-full px-3 py-2 text-xs border border-[#dcdce4] rounded-lg focus:ring-2 focus:ring-indigo-500 focus:outline-none"
                  placeholder="e.g. Persian (fa)"
                  required
                />
              </div>
            </div>

            <div className="flex items-center gap-2 pt-2">
              <input
                type="checkbox"
                id="isDefaultCheckbox"
                checked={isDefault}
                onChange={(e) => setIsDefault(e.target.checked)}
                className="h-4 w-4 text-indigo-600 rounded focus:ring-indigo-500"
              />
              <label htmlFor="isDefaultCheckbox" className="text-xs text-[#32324d] font-medium cursor-pointer">
                Set as default locale for the CMS
              </label>
            </div>

            <div className="flex justify-end gap-2 pt-3">
              <button
                type="button"
                onClick={() => setIsAdding(false)}
                className="px-4 py-2 bg-slate-100 text-slate-700 text-xs font-semibold rounded-lg hover:bg-slate-200"
              >
                Cancel
              </button>
              <button
                type="submit"
                className="px-4 py-2 bg-[#4945ff] text-white text-xs font-semibold rounded-lg hover:bg-[#2f27fd]"
              >
                Save Locale
              </button>
            </div>
          </form>
        )}

        {/* Locales Table */}
        <div className="bg-white rounded-xl border border-[#eaeaef] shadow-sm overflow-hidden">
          <div className="p-4 border-b border-[#eaeaef] bg-slate-50/50 flex items-center justify-between">
            <span className="text-xs font-bold text-[#32324d] uppercase tracking-wider">
              Installed Locales ({locales.length})
            </span>
          </div>

          {loading ? (
            <div className="p-8 text-center text-xs text-[#666687] flex items-center justify-center gap-2">
              <Clock className="w-4 h-4 animate-spin text-[#4945ff]" />
              Loading locales...
            </div>
          ) : (
            <table className="w-full text-left text-xs">
              <thead className="bg-[#f6f6f9] border-b border-[#eaeaef] text-[#666687] font-semibold text-[10px] uppercase">
                <tr>
                  <th className="py-3 px-4 w-20">Code</th>
                  <th className="py-3 px-4">Display Name</th>
                  <th className="py-3 px-4 w-32">Status</th>
                  <th className="py-3 px-4 text-right">Actions</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[#eaeaef]">
                {locales.map((loc) => (
                  <tr key={loc.id} className="hover:bg-slate-50/70 transition">
                    <td className="py-3.5 px-4 font-mono font-bold text-indigo-700">
                      <span className="px-2 py-0.5 rounded text-[10px] bg-indigo-50 border border-indigo-200">
                        {loc.code}
                      </span>
                    </td>
                    <td className="py-3.5 px-4 font-semibold text-[#32324d] flex items-center gap-2">
                      <span>{loc.name}</span>
                      {loc.isDefault && (
                        <span className="text-[10px] px-2 py-0.5 bg-emerald-50 text-emerald-700 border border-emerald-200 rounded-full font-normal flex items-center gap-1">
                          <Star className="w-2.5 h-2.5 fill-emerald-600 text-emerald-600" />
                          Default
                        </span>
                      )}
                    </td>
                    <td className="py-3.5 px-4 text-[#666687]">
                      {!loc.isDefault ? (
                        <button
                          onClick={() => handleSetDefault(loc)}
                          className="text-[11px] text-indigo-600 hover:text-indigo-800 font-medium hover:underline"
                        >
                          Set as default
                        </button>
                      ) : (
                        <span className="text-[11px] text-slate-400 font-medium">Default locale</span>
                      )}
                    </td>
                    <td className="py-3.5 px-4 text-right">
                      {!loc.isDefault ? (
                        <button
                          onClick={() => handleDeleteLocale(loc)}
                          className="text-slate-400 hover:text-red-600 p-1 rounded transition"
                          title="Delete locale"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      ) : (
                        <span className="text-slate-300 text-[10px] italic">Protected</span>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </div>
    </div>
  );
};
