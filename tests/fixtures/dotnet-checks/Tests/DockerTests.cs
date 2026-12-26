using System;
using System.IO;
using Xunit;

namespace Checks.Tests;

/// Skips itself outside CI without Docker, as the Docker tests of Constant Learning do.
[AttributeUsage(AttributeTargets.Method)]
public sealed class DockerFactAttribute : FactAttribute
{
    public DockerFactAttribute()
    {
        if (Environment.GetEnvironmentVariable("CI") is null && !File.Exists("/var/run/docker.sock"))
        {
            Skip = "Docker is not available.";
        }
    }
}

public sealed class DockerTests
{
    [DockerFact]
    public void NeedsDocker() => Assert.True(File.Exists("/var/run/docker.sock"));
}
