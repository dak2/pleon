n = ARGV.size
p 0xff26.to_s(16), (n - 255).to_s(2), n.to_s(36), 35.to_s(36)
p (2**70 + n).to_s(16)
puts "Invalid APU read at #{(0xff27 + n).to_s(16)}"
begin
  1.to_s(n + 37)
rescue ArgumentError => e
  p e.message
end
