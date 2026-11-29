class DbLocal
  def initialize
    @m = nil
  end

  def run
    if @m
      z = "dead"
    end
    z = 1
    p z
  end
end

DbLocal.new.run
