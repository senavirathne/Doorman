print(lab.run("Get-ComputerInfo | Select-Object OsName, OsVersion, OsBuildNumber, WindowsProductName | Format-List; whoami; query.exe user"))
print(lab.size())
