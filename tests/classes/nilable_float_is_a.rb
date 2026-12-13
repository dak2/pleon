class Slot
  def initialize(v)
    @v = v
  end

  def kind
    x = @v
    a = x.is_a?(Float)
    b = case x
        when Float then "float"
        when Integer then "int"
        else "nil"
        end
    puts "#{a} #{b}"
  end
end

Slot.new(nil).kind
Slot.new(3).kind
Slot.new(2.5).kind
