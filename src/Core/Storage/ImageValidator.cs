namespace ScriptDeck.Core.Storage;

public enum ImageValidationStatus
{
    Ok,
    Empty,
    TooLarge,
    UnsupportedFormat,
}

public sealed record ImageValidation(ImageValidationStatus Status, string? Message = null)
{
    public bool IsOk => Status == ImageValidationStatus.Ok;
}

/// <summary>Header/size checks for imported button pictures (plan §3: PNG/JPEG up to 2 MB).
/// Pixel-dimension checks and re-encoding happen in the WPF layer where the image is decoded.</summary>
public static class ImageValidator
{
    public const int MaxBytes = 2_000_000;

    public static ImageValidation Validate(byte[]? data)
    {
        if (data is null || data.Length == 0)
            return new ImageValidation(ImageValidationStatus.Empty, "Файл пуст.");

        if (data.Length > MaxBytes)
            return new ImageValidation(
                ImageValidationStatus.TooLarge,
                $"Файл больше {MaxBytes / 1_000_000} МБ.");

        if (!IsPng(data) && !IsJpeg(data))
            return new ImageValidation(
                ImageValidationStatus.UnsupportedFormat,
                "Поддерживаются только изображения PNG или JPEG.");

        return new ImageValidation(ImageValidationStatus.Ok);
    }

    public static bool IsPng(ReadOnlySpan<byte> d) =>
        d.Length >= 8 &&
        d[0] == 0x89 && d[1] == 0x50 && d[2] == 0x4E && d[3] == 0x47 &&
        d[4] == 0x0D && d[5] == 0x0A && d[6] == 0x1A && d[7] == 0x0A;

    public static bool IsJpeg(ReadOnlySpan<byte> d) =>
        d.Length >= 3 && d[0] == 0xFF && d[1] == 0xD8 && d[2] == 0xFF;
}
