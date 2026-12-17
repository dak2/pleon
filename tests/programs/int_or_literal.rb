x = 6 + ARGV.size
p x | 1, 1 | x, x | 0, x | -1, x | -8, -7 | x, x | 0x3fff_ffff_ffff_ffff
p x == (x | 1), (x + 1) == ((x + 1) | 1)
odd = 0
i = 0
while i < 10
  odd += 1 if i == (i | 1)
  i += 1
end
p odd
