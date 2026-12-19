using System.Runtime.InteropServices;
using System.Text;

namespace ScriptDeck.Core.Interop;

/// <summary>
/// Encoding helpers that talk to the Windows OEM code page (the code page cmd.exe reads batch
/// files with) without taking a dependency on System.Text.Encoding.CodePages.
/// CP866 on Russian Windows, CP437 on English — which is why Cyrillic inside .cmd scripts is
/// portable only on Russian Windows (documented limitation, plan §4).
/// </summary>
public static class OemCodec
{
    private const uint CP_OEMCP = 1;
    private const uint WC_NO_BEST_FIT_CHARS = 0x00000400;
    private const uint CP_ACP = 0;

    /// <summary>Numeric OEM code page of this machine (866 RU, 437 EN, ...).</summary>
    public static int OemCodePage => (int)GetOEMCP();

    /// <summary>Decode OEM bytes to a string (used as StandardOutputEncoding of child processes).</summary>
    public static string Decode(ReadOnlySpan<byte> bytes)
    {
        if (bytes.IsEmpty)
            return string.Empty;

        unsafe
        {
            fixed (byte* p = bytes)
            {
                var chars = new char[bytes.Length];
                fixed (char* c = chars)
                {
                    var written = MultiByteToWideChar(CP_OEMCP, 0, p, bytes.Length, c, chars.Length);
                    if (written <= 0)
                        return string.Empty;
                    return new string(c, 0, written);
                }
            }
        }
    }

    /// <summary>Encode a string to OEM bytes; returns null when a character has no representation
    /// (best-fit is disabled, so we never silently corrupt the script).</summary>
    public static byte[]? TryEncode(string text)
    {
        if (text.Length == 0)
            return Array.Empty<byte>();

        unsafe
        {
            var maxBytes = text.Length * 4; // worst case per char
            var buffer = new byte[maxBytes];
            var usedDefault = false;
            fixed (char* p = text)
            fixed (byte* b = buffer)
            {
                var written = WideCharToMultiByte(
                    CP_OEMCP, WC_NO_BEST_FIT_CHARS, p, text.Length, b, buffer.Length,
                    IntPtr.Zero, out usedDefault);
                if (written <= 0 || usedDefault)
                    return null;
                var result = new byte[written];
                Array.Copy(buffer, result, written);
                return result;
            }
        }
    }

    public static bool CanEncode(string text) => TryEncode(text) is not null;

    [DllImport("kernel32.dll")]
    private static extern uint GetOEMCP();

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    private static extern unsafe int MultiByteToWideChar(
        uint codePage, uint flags, byte* source, int sourceLength, char* destination, int destinationLength);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    private static extern unsafe int WideCharToMultiByte(
        uint codePage, uint flags, char* source, int sourceLength,
        byte* destination, int destinationLength, IntPtr defaultChar, out bool usedDefaultChar);
}

/// <summary>An <see cref="Encoding"/> that decodes bytes using the machine OEM code page.
/// Windows PowerShell 5.1 writes redirected stdout/stderr in the OEM code page, so this is the
/// correct decoder for child process output on any locale.</summary>
public sealed class OemEncoding : Encoding
{
    public static readonly OemEncoding Instance = new();

    private OemEncoding()
    {
    }

    public override int GetByteCount(char[] chars, int index, int count) =>
        OemCodec.TryEncode(new string(chars, index, count))?.Length ?? count;

    public override int GetBytes(char[] chars, int charIndex, int charCount, byte[] bytes, int byteIndex)
    {
        var encoded = OemCodec.TryEncode(new string(chars, charIndex, charCount)) ?? new byte[charCount];
        Array.Copy(encoded, 0, bytes, byteIndex, encoded.Length);
        return encoded.Length;
    }

    public override int GetCharCount(byte[] bytes, int index, int count) =>
        OemCodec.Decode(new ReadOnlySpan<byte>(bytes, index, count)).Length;

    public override int GetChars(byte[] bytes, int byteIndex, int byteCount, char[] chars, int charIndex)
    {
        var decoded = OemCodec.Decode(new ReadOnlySpan<byte>(bytes, byteIndex, byteCount));
        decoded.CopyTo(0, chars, charIndex, decoded.Length);
        return decoded.Length;
    }

    public override int GetMaxByteCount(int charCount) => charCount;

    public override int GetMaxCharCount(int byteCount) => byteCount;

    public override string WebName => "oem";

    public override string EncodingName => $"OEM ({OemCodec.OemCodePage})";
}
