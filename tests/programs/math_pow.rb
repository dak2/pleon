puts Math.cbrt(27.0)
puts Math.sin(0.0)
puts Math.cos(0)
puts Math.exp(0)
puts Math.log(1.0)
puts Math.log2(8)
puts Math.log10(1000.0)
puts Math.atan2(0.0, 1)
puts Math.hypot(3, 4.0)
puts Math.tanh(0.0)
puts (Math.sin(1.0) - 0.8414709848078965).abs < 1.0e-12
puts (Math.atan(1.0) * 4 - 3.141592653589793).abs < 1.0e-12
begin
  Math.log(-1.0)
rescue Math::DomainError => e
  puts e.message
end
begin
  Math.acos(2)
rescue Math::DomainError => e
  puts e.message
end
puts 2 ** 10
puts (-3) ** 3
puts 7 ** 0
puts 2 ** 62
puts 2.0 ** 0.5
puts 2 ** 0.5
puts 1.5 ** 2
puts (-8.0) ** 3
x = 3
x **= 2
puts x
begin
  puts 0 ** -1
rescue ZeroDivisionError => e
  puts e.message
end
puts Math.sqrt(-0.0)
puts 1 ** -5
puts (-1) ** -3
puts (-1) ** -2
