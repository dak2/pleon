n = ARGV.size
s = n + 0x3fe
p [0x3ff, s].min + 1
p [8, n << 4].max << 2
p [3, n, 2].min, [3, n, 2].max
p [1.5, -2.0].min
a = "x"
b = "x"
[a, b].max << "1"
[a, b].min << "2"
p a, b
p [n + 1.0, 1].max, [n + 1, 1.0].max, [n + 1.0, 1].min, [n + 1, 1.0].min
p [2**53 + 1 + n, 2.0**53].max, [2.0**53, 2**53 + 1 + n].min
p [2**64 + n, 2.0**64].max, [2.0**64, 2**64 + n].min, [2**64 + 1 + n, 2.0**64].max
p [1.5, n, 3].max, [n + 3, 1.5, 2].min, [n + 1, 2.5, 1].max + 1
s = "b" * (n + 1)
p [s, "a", "ab", "B"].min, [s, "a", "ab", "B"].max, ["z", "~"].max
p ["a"].min, [n].max, [2.5 + n].min
u = n == 0 ? 1 : 2.5
p [u, 2].max, [0, u].min
p [n, -n - 1, n + 1].max.abs
nan = 0.0 / (n * 1.0)
p [nan].max, [nan].min != [nan].min
begin
  p [1.0, nan].max
rescue ArgumentError => e
  p e.message
end
begin
  p [1.0, nan, 5].min
rescue ArgumentError => e
  p e.message
end
begin
  p [nan, 1.0].max
rescue ArgumentError => e
  p e.message
end
begin
  p [nan, 1.0, 5].min
rescue ArgumentError => e
  p e.message
end
begin
  p [n, nan].max
rescue ArgumentError => e
  p e.message
end
begin
  p [n, nan, 5].min
rescue ArgumentError => e
  p e.message
end
begin
  p [nan, n].max
rescue ArgumentError => e
  p e.message
end
begin
  p [nan, n, 5].min
rescue ArgumentError => e
  p e.message
end
begin
  p [2**64, nan].max
rescue ArgumentError => e
  p e.message
end
begin
  p [2**64, nan, 5].min
rescue ArgumentError => e
  p e.message
end
begin
  p [nan, 2**64].max
rescue ArgumentError => e
  p e.message
end
begin
  p [nan, 2**64, 5].min
rescue ArgumentError => e
  p e.message
end
begin
  p [nan, nan].min
rescue ArgumentError => e
  p e.message
end
