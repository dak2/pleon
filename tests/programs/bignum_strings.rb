b = 18446744073709551616
s = +"hello"
puts s[1, 2]
puts s.index("l", 3)
s.setbyte(0, b + 72)
puts s
s.setbyte(1, -b + 69)
puts s
puts "ab" * 3
t = +"x"
t << 104 << 105
puts t
puts 104.chr
p "ab".bytes
putc 65
puts ""
printf("%d and %d\n", b, -b)
begin
  p("ab"[b, 1])
rescue RangeError => e
  puts e.message
end
begin
  p("ab"[0, b])
rescue RangeError => e
  puts e.message
end
begin
  p("ab".index("a", b))
rescue RangeError => e
  puts e.message
end
begin
  p("ab" * b)
rescue RangeError => e
  puts e.message
end
begin
  p(b.chr)
rescue RangeError => e
  puts e.message
end
begin
  p((+"a") << b)
rescue RangeError => e
  puts e.message
end
begin
  p((+"a") << -1)
rescue RangeError => e
  puts e.message
end
begin
  p(300.chr)
rescue RangeError => e
  puts e.message
end
begin
  p((+"ab").setbyte(b, 1))
rescue RangeError => e
  puts e.message
end
xs = [1, b, b + 1]
ys = [1, b * 1, b + 1]
puts xs == ys
puts xs != [1, b, b]
p [b + 2, b, b + 1, 3].sort_by { |x| -x }
[b, b + 1].each_with_index { |x, i| puts x + i }
t1 = [b, "a"] #: [Integer, String]
t2 = [b * 1, "a"] #: [Integer, String]
puts t1 == t2
m1 = [b, "a"] #: Array[Integer | String]
m2 = ["a", b] #: Array[Integer | String]
puts m1 == m2
puts Process.clock_gettime(Process::CLOCK_MONOTONIC) > 0
