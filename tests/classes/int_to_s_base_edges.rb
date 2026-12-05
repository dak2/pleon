n = ARGV.size
p 0xff26.to_s(16), (n - 255).to_s(2), n.to_s(36), 35.to_s(36)
p (2**70 + n).to_s(16)
puts "Invalid APU read at #{(0xff27 + n).to_s(16)}"
begin
  1.to_s(n + 37)
rescue ArgumentError => e
  p e.message
end
p (-(2**70) - n).to_s(16), (-(2**64) + n).to_s(2), (-n - 255).to_s(16), (-(2**62) - n).to_s(36)
p (n - 4611686018427387904).to_s(2).size, 0xdeadbeef.to_s(n + 8), (n + 1234567).to_s(7)
[n + 1, n, n - 2, n + 37, n + 36, n + 2].each do |base|
  puts (n + 10).to_s(base)
rescue ArgumentError => e
  p e.message
end
begin
  (2**70).to_s(n + 1)
rescue ArgumentError => e
  p e.message
end
begin
  5.to_s(2**70 + n)
rescue RangeError => e
  p e.message
end
begin
  5.to_s(-(2**64) - n)
rescue RangeError => e
  p e.message
end
base = n == 0 ? nil : 2
begin
  puts 10.to_s(base)
rescue TypeError => e
  p e.message
end
