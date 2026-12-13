min = -4611686018427387904
puts min / -1
puts min % -1
puts (-7) / 2
puts (-7) % 2
puts 7 / -2
puts 7 % -2
big = 18446744073709551616
puts big / 3
puts big % 3
puts (-big) / 3
puts (-big) % 3
puts big % -3
puts big / big
puts 10 / big
puts (-10) / big
puts (-10) % big
p big.divmod(-7)
p 10.divmod(big)
p (-10).divmod(big)
p min.divmod(-1)
begin
  puts big / 0
rescue ZeroDivisionError => e
  puts e.message
end
begin
  puts big % (big - big)
rescue ZeroDivisionError => e
  puts e.message
end
puts 3 ** 40
puts (-3) ** 41
puts big ** 3
puts 2 ** 64 == big
puts 1 ** big
puts (-1) ** (big + 1)
puts 0 ** big
puts 7 ** 0
begin
  puts 2 ** big
rescue ArgumentError => e
  puts e.message
end
begin
  puts 2 ** 100000000000
rescue ArgumentError => e
  puts e.message
end
puts 1 << 62
puts 1 << 63
puts 1 << 64
puts -1 << 63
puts 5 << 62
puts big >> 1
puts big >> 70
puts (-big) >> 70
puts 1 >> big
puts (-1) >> big
puts big << -3
puts 0 << big
puts 4611686018427387903 >> 1
