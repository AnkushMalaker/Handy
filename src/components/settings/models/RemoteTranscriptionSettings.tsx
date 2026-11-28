import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { useSettingsStore } from "@/stores/settingsStore";
import { SettingContainer, SettingsGroup, ToggleSwitch } from "@/components/ui";
import { Input } from "@/components/ui/Input";

export const RemoteTranscriptionSettings: React.FC = () => {
  const { t } = useTranslation("remoteTranscription");
  const settings = useSettingsStore((state) => state.settings);
  const refreshSettings = useSettingsStore((state) => state.refreshSettings);
  const [enabled, setEnabled] = useState(false);
  const [url, setUrl] = useState("");
  const [apiKey, setApiKey] = useState("");
  const [model, setModel] = useState("");
  const [saving, setSaving] = useState(false);
  const [fallbackEnabled, setFallbackEnabled] = useState(false);
  const [fallbackUrl, setFallbackUrl] = useState("");
  const [fallbackKey, setFallbackKey] = useState("");
  const [fallbackModel, setFallbackModel] = useState("");
  const [savingFallback, setSavingFallback] = useState(false);
  const [fallbackStatus, setFallbackStatus] = useState<
    "saved" | "error" | null
  >(null);

  const savedFallbackEnabled = settings?.remote_transcription_fallback_enabled;
  const savedFallbackUrl = settings?.remote_transcription_fallback_url;
  const savedFallbackKey = settings?.remote_transcription_api_keys?.fallback;
  const savedFallbackModel = settings?.remote_transcription_fallback_model;
  useEffect(() => {
    setFallbackEnabled(savedFallbackEnabled ?? false);
    setFallbackUrl(savedFallbackUrl ?? "");
    setFallbackKey(savedFallbackKey ?? "");
    setFallbackModel(savedFallbackModel ?? "");
  }, [
    savedFallbackEnabled,
    savedFallbackUrl,
    savedFallbackKey,
    savedFallbackModel,
  ]);

  const saveFallback = async () => {
    setSavingFallback(true);
    setFallbackStatus(null);
    try {
      const result = await commands.changeRemoteTranscriptionFallbackSetting(
        fallbackEnabled,
        fallbackUrl,
        fallbackKey,
        fallbackModel,
      );
      if (result.status === "ok") {
        await refreshSettings();
        setFallbackStatus("saved");
      } else {
        setFallbackStatus("error");
      }
    } catch {
      setFallbackStatus("error");
    } finally {
      setSavingFallback(false);
    }
  };

  useEffect(() => {
    if (!settings) return;
    setEnabled(settings.remote_transcription_enabled ?? false);
    setUrl(settings.remote_transcription_url ?? "");
    setApiKey(settings.remote_transcription_api_keys?.remote ?? "");
    setModel(settings.remote_transcription_model ?? "");
  }, [settings]);

  const save = async (nextEnabled = enabled) => {
    setSaving(true);
    try {
      await commands.changeRemoteTranscriptionSetting(
        nextEnabled,
        url,
        apiKey,
        model,
      );
      await refreshSettings();
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <SettingsGroup title={t("title")}>
        <ToggleSwitch
          checked={enabled}
          onChange={(value) => {
            setEnabled(value);
            void save(value);
          }}
          disabled={!enabled && !url.trim()}
          isUpdating={saving}
          label={t("enabled")}
          description={t("enabledDescription")}
          grouped
        />
        <SettingContainer
          title={t("url")}
          description={t("urlDescription")}
          grouped
        >
          <Input
            value={url}
            onChange={(event) => setUrl(event.target.value)}
            onBlur={() => void save()}
            placeholder="http://localhost:8000/api/v1"
            className="w-80"
          />
        </SettingContainer>
        <SettingContainer
          title={t("apiKey")}
          description={t("apiKeyDescription")}
          grouped
        >
          <Input
            type="password"
            value={apiKey}
            onChange={(event) => setApiKey(event.target.value)}
            onBlur={() => void save()}
            className="w-80"
          />
        </SettingContainer>
        <SettingContainer
          title={t("model")}
          description={t("modelDescription")}
          grouped
        >
          <Input
            value={model}
            onChange={(event) => setModel(event.target.value)}
            onBlur={() => void save()}
            placeholder="e.g. whisper-1"
            className="w-80"
          />
        </SettingContainer>
      </SettingsGroup>
      <SettingsGroup title={t("fallbackTitle")}>
        <ToggleSwitch
          checked={fallbackEnabled}
          onChange={(value) => {
            setFallbackEnabled(value);
            setFallbackStatus(null);
          }}
          disabled={savingFallback}
          label={t("fallbackEnabled")}
          description={t("fallbackDescription")}
          descriptionMode="inline"
          grouped
        />
        <SettingContainer
          title={t("fallbackUrl")}
          description={t("fallbackUrlDescription")}
          grouped
        >
          <Input
            aria-label={t("fallbackUrl")}
            value={fallbackUrl}
            onChange={(event) => {
              setFallbackUrl(event.target.value);
              setFallbackStatus(null);
            }}
            placeholder="https://…"
            autoCapitalize="none"
            spellCheck={false}
            disabled={savingFallback}
            className="w-80"
          />
        </SettingContainer>
        <SettingContainer
          title={t("fallbackKey")}
          description={t("fallbackKeyDescription")}
          grouped
        >
          <Input
            aria-label={t("fallbackKey")}
            value={fallbackKey}
            onChange={(event) => {
              setFallbackKey(event.target.value);
              setFallbackStatus(null);
            }}
            type="password"
            autoComplete="off"
            disabled={savingFallback}
            className="w-80"
          />
        </SettingContainer>
        <SettingContainer
          title={t("fallbackModel")}
          description={t("fallbackModelDescription")}
          grouped
        >
          <Input
            aria-label={t("fallbackModel")}
            value={fallbackModel}
            onChange={(event) => {
              setFallbackModel(event.target.value);
              setFallbackStatus(null);
            }}
            disabled={savingFallback}
            className="w-80"
          />
        </SettingContainer>
        <div className="flex items-center justify-end gap-3 p-3">
          <span
            role="status"
            className={
              fallbackStatus === "error" ? "text-sm text-red-500" : "text-sm"
            }
          >
            {fallbackStatus
              ? t(
                  fallbackStatus === "saved"
                    ? "fallbackSaved"
                    : "fallbackError",
                )
              : null}
          </span>
          <button
            type="button"
            disabled={savingFallback || !settings}
            onClick={() => void saveFallback()}
            className="cursor-pointer rounded-md border border-line-strong bg-wash px-3 py-2 text-sm font-semibold hover:bg-logo-primary/10 disabled:cursor-default disabled:opacity-50"
          >
            {t("fallbackSave")}
          </button>
        </div>
      </SettingsGroup>
    </>
  );
};
