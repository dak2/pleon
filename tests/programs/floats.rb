class Particle
  def initialize(x, v)
    @x = x
    @v = v
  end

  def step(dt)
    @x = @x + @v * dt
  end

  def x
    @x
  end
end

def mean(a, b)
  (a + b) / 2
end

puts 1.5
puts 1.0 + 2
puts 3 * 0.5
puts 7 / 2.0
puts 10.0 - 0.25
puts 7.5 % 2
puts -7.5 % 2
puts 7.5 % -2
puts 1.0 / 3
puts 1.0 / 0
puts -1.0 / 0
puts 1e20
puts 0.00001
puts 100.0
puts -2.5
puts mean(1.0, 2.0)
puts 1 < 1.5
puts 2.0 <= 2
puts 3 == 3.0
puts 2.5 != 2.5
puts 9007199254740993 == 9007199254740992.0
puts 3.7.to_i
puts -3.7.to_i
puts 3.7.floor
puts -3.7.ceil
puts 2.5.round
puts -2.5.round
puts -3.5.abs
puts 3.to_f
puts Math.sqrt(2)
puts Math.sqrt(16)
puts "v=#{0.5} n=#{2}"
puts 2.25.to_s + "!"
p = Particle.new(0.0, 1.5)
3.times { p.step(0.5) }
puts p.x
x = 0.1
sum = 0.0
while x < 1.0
  sum += x
  x += 0.1
end
puts sum
puts 9007199254740993 > 9007199254740992.0
puts 9007199254740993 < 9007199254740992.0
puts 9223372036854775807 < 9.3e18
puts -9223372036854775807 > -9.3e18
puts 9007199254740992.0 < 9007199254740993
