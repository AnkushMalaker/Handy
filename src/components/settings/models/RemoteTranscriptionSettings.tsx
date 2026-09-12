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
  );
};
