s = "hello"
puts s[0]
puts s[4]
puts s[-1]
puts s[5].nil?
puts s[-6].nil?
u = "aé🍣z"
puts u[1]
puts u[2]
puts u[-1]
puts u[4].nil?
line = ""
i = 0
while i < 7
  line = line + s[i % s.length]
  i += 1
end
puts line
w = ""
k = 0
while k < 20
  w = w + "あい"
  k += 1
end
puts w[0]
puts w[17]
puts w[39]
puts w[-1]
puts w[-40]
puts w[40].nil?
puts w[-41].nil?
