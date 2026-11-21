class CbiCalc
  OPS = [10, 20]

  def self.calc = OPS[1] + 1

  @y = OPS[0]
  @n = 0
  @x = calc
  if @y
    @n += 1
  end
  [1, 2].each { @n += 1 }
  puts @x
  puts @y
  puts @n

  def self.x = @x
end

puts CbiCalc.x
