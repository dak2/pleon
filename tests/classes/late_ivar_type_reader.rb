class LrBox
  attr_reader :n

  def reset
    @n = 1
  end
end

b = LrBox.new
puts "start"
puts b.n
