def greet(name)
  "Hello, " + name + "!"
end

s = "abc"
t = s + "def"
puts t
puts t.length
puts "héllo".size
puts s == "abc"
puts s != "abc"
puts greet("Pleon")
n = 42
puts "n = #{n}, s = #{s}"
puts "#{-n}#{n * 2}"
puts ""
puts "line\n"
puts "tab\there"
empty = "#{}"
puts empty.length
puts (-9223372036854775807 - 1).to_s
