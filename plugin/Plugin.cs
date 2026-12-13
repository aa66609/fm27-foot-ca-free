#nullable enable

using System;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Runtime.Versioning;
using System.Text;
using BepInEx;
using BepInEx.Unity.IL2CPP;

[assembly: TargetFramework(".NETCoreApp,Version=v6.0", FrameworkDisplayName = ".NET 6.0")]
[assembly: AssemblyTitle("FM27 Foot-Free CA")]
[assembly: AssemblyProduct("FM27 Foot-Free CA")]
[assembly: AssemblyVersion("1.1.0.0")]
[assembly: AssemblyFileVersion("1.1.0.0")]
[assembly: AssemblyInformationalVersion("1.1.0")]

namespace FM27FootCaFree;

/// <summary>
/// Thin BepInEx 6 (IL2CPP / .NET 6) loader that passes UTF-8 sibling paths to
/// <c>fm27_foot_ca_hook.dll</c>. Zero third-party plugin dependencies.
/// </summary>
[BepInPlugin(PluginGuid, PluginName, PluginVersion)]
public sealed class Plugin : BasePlugin
{
    public const string PluginGuid = "com.fm27footcafree.plugin";
    public const string PluginName = "FM27 Foot-Free CA";
    public const string PluginVersion = "1.1.0";

    // Retained for process lifetime while native trampolines point into the DLL.
    private static IntPtr _nativeHookHandle;

    public override void Load()
    {
        string? pluginDir = Path.GetDirectoryName(typeof(Plugin).Assembly.Location);
        if (string.IsNullOrEmpty(pluginDir))
        {
            pluginDir = Path.Combine(Paths.PluginPath, "FM27FootCaFree");
        }

        string hookDllPath = Path.Combine(pluginDir, "fm27_foot_ca_hook.dll");
        string cfgPath = Path.Combine(pluginDir, "foot_ca_free.cfg");
        string logPath = Path.Combine(pluginDir, "FM27FootCaFree.log");

        if (!File.Exists(hookDllPath))
        {
            Log.LogError($"{PluginName} {PluginVersion}: missing native hook library at {hookDllPath}");
            return;
        }

        try
        {
            _nativeHookHandle = NativeLibrary.Load(hookDllPath);
            IntPtr startExport = NativeLibrary.GetExport(_nativeHookHandle, "fm27_foot_ca_start");

            int status = InvokeHookStart(startExport, cfgPath, logPath);
            switch (status)
            {
                case 0:
                    Log.LogInfo($"{PluginName} {PluginVersion} background worker started — hook installation status will be written to {logPath} (config: {cfgPath})");
                    break;
                case 1:
                    Log.LogWarning($"{PluginName} {PluginVersion} inactive — foot_ca_free.cfg is invalid or unreadable ({cfgPath}); fix the config and restart FM27. See {logPath} for details.");
                    break;
                case 2:
                    Log.LogError($"{PluginName} {PluginVersion} failed to spawn native hook worker thread. See {logPath} for details.");
                    break;
                case 3:
                    Log.LogInfo($"{PluginName} {PluginVersion} native hook is already running.");
                    break;
                default:
                    Log.LogWarning($"{PluginName} {PluginVersion} native hook returned unexpected status code {status}.");
                    break;
            }
        }
        catch (Exception ex)
        {
            Log.LogError($"{PluginName} {PluginVersion} failed to initialize native hook ({hookDllPath}): {ex}");
        }
    }

    private static unsafe int InvokeHookStart(IntPtr exportAddress, string cfgPath, string logPath)
    {
        byte[] cfgUtf8 = Encoding.UTF8.GetBytes(cfgPath);
        byte[] logUtf8 = Encoding.UTF8.GetBytes(logPath);

        var startFn = (delegate* unmanaged[Cdecl]<byte*, nuint, byte*, nuint, int>)exportAddress;
        fixed (byte* cfgPtr = cfgUtf8)
        fixed (byte* logPtr = logUtf8)
        {
            return startFn(cfgPtr, (nuint)cfgUtf8.Length, logPtr, (nuint)logUtf8.Length);
        }
    }
}
