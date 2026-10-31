class Cell
  attr_reader :v, :zz

  private

  attr_writer :w

  def initialize
    @v = 1
    @w = 2
  end
end
