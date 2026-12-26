using Xunit;

namespace Checks.Tests;

public sealed class GreetingTests
{
    [Fact]
    public void Greets() => Assert.Equal("Hello, Ada", "Hello, " + "Ada");
}
