big = 18446744073709551616
inf = 1.0 / 0.0
nan = 0.0 / 0.0
puts big.to_f
puts (big + 2048).to_f == big.to_f
puts (big + 2049).to_f == 18446744073709555712.0
puts (big + 6144).to_f == 18446744073709559808.0
puts (10 ** 400).to_f
puts (-(10 ** 400)).to_f
puts big == 18446744073709551616.0
puts big + 1 > 18446744073709551616.0
puts big + 1 == 18446744073709551616.0
puts big < inf
puts big > -inf
puts big == nan
puts big < nan
puts 1.0 < big
puts 18446744073709551616.0 >= big + 1
puts big + 0.5
puts 0.5 * big
puts big / 2.0
puts 2.0 ** 70 == (2 ** 70).to_f
puts 1e30.to_i
puts (-1.5e19).floor
puts 1e19.round
puts 1e19.ceil
puts 4611686018427387904.0.to_i
puts Math.sqrt(big)
puts (big * big).to_f
begin
  puts nan.to_i
rescue FloatDomainError => e
  puts e.message
end
begin
  puts inf.floor
rescue FloatDomainError => e
  puts e.message
end
