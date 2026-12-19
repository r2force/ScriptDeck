using ScriptDeck.Core.Storage;
using Xunit;

namespace ScriptDeck.UnitTests;

public class ImageValidatorTests
{
    private static byte[] Png()
    {
        // minimal PNG signature + padding
        var data = new byte[64];
        new byte[] { 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A }.CopyTo(data, 0);
        return data;
    }

    private static byte[] Jpeg()
    {
        var data = new byte[64];
        data[0] = 0xFF;
        data[1] = 0xD8;
        data[2] = 0xFF;
        data[3] = 0xE0;
        return data;
    }

    [Fact]
    public void Png_And_Jpeg_Are_Accepted()
    {
        Assert.True(ImageValidator.Validate(Png()).IsOk);
        Assert.True(ImageValidator.Validate(Jpeg()).IsOk);
    }

    [Fact]
    public void Empty_Input_Is_Rejected()
    {
        Assert.Equal(ImageValidationStatus.Empty, ImageValidator.Validate(Array.Empty<byte>()).Status);
        Assert.Equal(ImageValidationStatus.Empty, ImageValidator.Validate(null).Status);
    }

    [Fact]
    public void Gif_Is_Rejected()
    {
        var data = System.Text.Encoding.ASCII.GetBytes("GIF89a........");
        Assert.Equal(ImageValidationStatus.UnsupportedFormat, ImageValidator.Validate(data).Status);
    }

    [Fact]
    public void Files_Over_2MB_Are_Rejected()
    {
        var data = new byte[ImageValidator.MaxBytes + 1];
        new byte[] { 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A }.CopyTo(data, 0);
        Assert.Equal(ImageValidationStatus.TooLarge, ImageValidator.Validate(data).Status);
    }

    [Fact]
    public void Exactly_2MB_Is_Still_Accepted()
    {
        var data = new byte[ImageValidator.MaxBytes];
        new byte[] { 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A }.CopyTo(data, 0);
        Assert.True(ImageValidator.Validate(data).IsOk);
    }
}
