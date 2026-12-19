using ScriptDeck.Core.Model;
using ScriptDeck.Core.Validation;
using Xunit;

namespace ScriptDeck.UnitTests;

public class ButtonValidatorTests
{
    private static ScriptButton Valid() => new()
    {
        Label = "Тест",
        Script = "Write-Output 1",
        TimeoutSeconds = 300,
        Trigger = TriggerKind.Manual,
    };

    [Fact]
    public void Valid_Button_Passes()
    {
        Assert.True(ButtonValidator.Validate(Valid()).Ok);
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    public void Empty_Label_Is_Rejected(string label)
    {
        var b = Valid();
        b.Label = label;
        Assert.False(ButtonValidator.Validate(b).Ok);
    }

    [Fact]
    public void Too_Long_Label_Is_Rejected()
    {
        var b = Valid();
        b.Label = new string('я', ButtonValidator.MaxLabelLength + 1);
        Assert.False(ButtonValidator.Validate(b).Ok);
    }

    [Fact]
    public void Empty_Script_Is_Rejected()
    {
        var b = Valid();
        b.Script = "  ";
        Assert.False(ButtonValidator.Validate(b).Ok);
    }

    [Theory]
    [InlineData(0)]
    [InlineData(9)]
    [InlineData(3601)]
    public void Timeout_Bounds_Are_Enforced(int timeout)
    {
        var b = Valid();
        b.TimeoutSeconds = timeout;
        Assert.False(ButtonValidator.Validate(b).Ok);
    }

    [Fact]
    public void Cron_Trigger_Requires_A_Valid_Expression()
    {
        var b = Valid();
        b.Trigger = TriggerKind.Cron;
        b.Cron = "boom";
        Assert.False(ButtonValidator.Validate(b).Ok);

        b.Cron = "0 9 * * 1-5";
        Assert.True(ButtonValidator.Validate(b).Ok);
    }

    [Fact]
    public void Missing_Working_Directory_Is_Rejected()
    {
        var b = Valid();
        b.WorkingDirectory = Path.Combine(Path.GetTempPath(), Guid.NewGuid().ToString("N"));
        Assert.False(ButtonValidator.Validate(b).Ok);
    }

    [Fact]
    public void Cmd_Script_With_Unrepresentable_Characters_Is_Rejected()
    {
        var b = Valid();
        b.Interpreter = InterpreterKind.Cmd;
        b.Script = "echo 🚀 no way for OEM";
        Assert.False(ButtonValidator.Validate(b).Ok);
    }

    [Fact]
    public void Cmd_Script_With_ASCII_Passes()
    {
        var b = Valid();
        b.Interpreter = InterpreterKind.Cmd;
        b.Script = "echo hello";
        Assert.True(ButtonValidator.Validate(b).Ok);
    }

    [Fact]
    public void Trigger_Choices_Do_Not_Contain_Logoff_Or_Shutdown()
    {
        // Waived requirement: no logoff/shutdown triggers in v1.
        Assert.DoesNotContain(ButtonValidator.TriggerChoices, c => c.Value == TriggerKind.Manual && c.Title.Contains("выход"));
        Assert.Equal(4, ButtonValidator.TriggerChoices.Count);
        Assert.DoesNotContain(ButtonValidator.TriggerChoices, c => c.Title.Contains("logoff", StringComparison.OrdinalIgnoreCase));
        Assert.DoesNotContain(ButtonValidator.TriggerChoices, c => c.Title.Contains("shutdown", StringComparison.OrdinalIgnoreCase));
    }
}
